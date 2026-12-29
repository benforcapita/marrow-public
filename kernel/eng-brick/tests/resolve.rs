use std::sync::Mutex;

use eng_brick::{BrickManifest, GameManifest, ManifestError, Plan, resolve};
use eng_core::{RuntimeBuilder, Slot};

type Test = Result<(), Box<dyn std::error::Error>>;

fn brick(name: &str, rest: &str) -> Result<BrickManifest, ManifestError> {
    let source = format!("name = '{name}'\nversion = '1.0.0'\n{rest}");
    BrickManifest::parse(&format!("{name}.toml"), &source)
}

/// A brick with one `simulate` system called `go`.
fn mover(name: &str) -> Result<BrickManifest, ManifestError> {
    brick(name, "[systems.go]\nphase = 'simulate'")
}

fn select(names: &[&str], rest: &str) -> Result<GameManifest, ManifestError> {
    let bricks = names
        .iter()
        .map(|name| format!("[bricks.{name}]\nversion = '1.0.0'\n"));
    GameManifest::parse(
        "game.toml",
        &format!("{}{rest}", bricks.collect::<String>()),
    )
}

fn plan(game: &GameManifest, bricks: &[BrickManifest]) -> Result<Plan, ManifestError> {
    resolve(game, bricks)
}

fn names(plan: &Plan) -> Vec<String> {
    let name = |system: &eng_brick::PlannedSystem| format!("{}/{}", system.brick, system.name);
    plan.systems().iter().map(name).collect()
}

fn rejected(
    result: Result<Plan, ManifestError>,
    code: &str,
    file: Option<&str>,
    words: &[&str],
    hint: &str,
) -> Test {
    let error = result.err().ok_or_else(|| format!("accepted {code}"))?;
    assert_eq!((error.code, error.file.as_deref()), (code, file), "{error}");
    for word in words {
        assert!(error.message.contains(word), "{word}: {error}");
    }
    assert!(error.hint.contains(hint), "{hint}: {error}");
    Ok(())
}

#[test]
fn an_empty_selection_ignores_available_bricks() -> Test {
    let plan = plan(&select(&[], "")?, &[mover("idle")?])?;
    assert!(plan.bricks().is_empty() && plan.providers().is_empty() && plan.systems().is_empty());
    Ok(())
}

#[test]
fn a_selection_needs_exactly_one_matching_brick() -> Test {
    let game = select(&["mover"], "")?;
    let code = "brick.registration_mismatch";
    let file = Some("game.toml");
    rejected(
        plan(&game, &[]),
        code,
        file,
        &["mover 1.0.0", "no version"],
        "",
    )?;
    let newer = || BrickManifest::parse("new.toml", "name = 'mover'\nversion = '2.0.0'");
    rejected(
        plan(&game, &[newer()?]),
        code,
        file,
        &["1.0.0", "2.0.0"],
        "",
    )?;
    let twice = [mover("mover")?, mover("mover")?];
    rejected(
        plan(&game, &twice),
        code,
        file,
        &["twice", "mover.toml"],
        "",
    )?;
    let resolved = plan(&game, &[newer()?, mover("mover")?])?;
    assert_eq!(resolved.bricks()["mover"].to_string(), "1.0.0");
    Ok(())
}

#[test]
fn a_capability_has_one_provider_and_either_can_fill_it() -> Test {
    let bricks = [
        brick("day", "provides = ['light']")?,
        brick("night", "provides = ['light']")?,
    ];
    for name in ["day", "night"] {
        let resolved = plan(&select(&[name], "")?, &bricks)?;
        assert_eq!(resolved.providers()["light"], name);
    }
    rejected(
        plan(&select(&["night", "day"], "")?, &bricks),
        "brick.competing_providers",
        Some("game.toml"),
        &["day", "night", "light"],
        "",
    )
}

#[test]
fn the_plan_does_not_depend_on_input_order() -> Test {
    let steps = [
        "[systems.b]\nphase = 'simulate'\n",
        "[systems.a]\nphase = 'simulate'\n",
    ];
    let rest = "[systems.show]\nphase = 'draw'\n[systems.set]\nphase = 'startup'\n";
    let forward = [
        mover("x")?,
        brick("y", &[steps[0], steps[1], rest].concat())?,
        mover("z")?,
    ];
    let backward = [
        mover("z")?,
        brick("y", &[rest, steps[1], steps[0]].concat())?,
        mover("x")?,
    ];
    let expected = plan(&select(&["x", "y", "z"], "")?, &forward)?;
    assert_eq!(
        names(&expected),
        ["y/set", "x/go", "y/a", "y/b", "z/go", "y/show"]
    );
    assert!(
        expected
            .systems()
            .iter()
            .all(|system| system.after.is_empty())
    );
    assert_eq!(plan(&select(&["z", "y", "x"], "")?, &backward)?, expected);
    Ok(())
}

#[test]
fn the_game_connects_bricks_and_changes_their_recommendations() -> Test {
    let first = "[systems.first]\nphase = 'simulate'\nafter = ['second']\n";
    let second = "[systems.second]\nphase = 'simulate'\n";
    let bricks = [brick("a", &[first, second].concat())?, mover("b")?];
    let resolved = plan(&select(&["a", "b"], "")?, &bricks)?;
    assert_eq!(names(&resolved), ["a/second", "a/first", "b/go"]);
    assert_eq!(resolved.systems()[1].after, ["a/second"]);

    let game = select(
        &["a", "b"],
        "[bricks.a.systems.second]\nafter_bricks = ['b']",
    )?;
    let resolved = plan(&game, &bricks)?;
    assert_eq!(names(&resolved), ["b/go", "a/second", "a/first"]);
    assert_eq!(resolved.systems()[1].after, ["b/go"]);

    let game = select(&["a", "b"], "[bricks.a.systems.first]\nafter = []")?;
    let resolved = plan(&game, &bricks)?;
    assert_eq!(names(&resolved), ["a/first", "a/second", "b/go"]);

    // An order against an earlier phase already holds.
    let game = select(&["a", "b"], "[bricks.a.systems.first]\nphase = 'react'")?;
    let resolved = plan(&game, &bricks)?;
    assert_eq!(names(&resolved), ["a/second", "b/go", "a/first"]);
    assert_eq!(resolved.systems()[2].slot, Slot::React);
    assert!(resolved.systems()[2].after.is_empty());
    Ok(())
}

#[test]
fn impossible_orders_are_rejected_where_they_can_be_fixed() -> Test {
    let step = |name: &str, phase: &str, after: &str| {
        format!("[systems.{name}]\nphase = '{phase}'\nafter = [{after}]\n")
    };
    for (systems, code, words, hint) in [
        (
            step("a", "react", "'ghost'"),
            "schedule.unknown_system",
            ["lone/a", "ghost"],
            "same brick",
        ),
        (
            step("a", "prepare", "'b'") + &step("b", "react", ""),
            "schedule.later_phase",
            ["lone/a", "React"],
            "game.toml",
        ),
        (
            step("a", "react", "'b'") + &step("b", "react", "'a'"),
            "schedule.cycle",
            ["lone/a", "lone/b"],
            "remove one of the orders",
        ),
    ] {
        let bricks = [brick("lone", &systems)?];
        let result = plan(&select(&["lone"], "")?, &bricks);
        rejected(result, code, Some("lone.toml"), &words, hint)?;
    }

    let bricks = [
        mover("a")?,
        mover("b")?,
        brick("lamp", &step("show", "draw", ""))?,
    ];
    for (change, code, words, hint) in [
        (
            "[bricks.a.systems.gone]",
            "schedule.unknown_system",
            ["bricks.a", "gone"],
            "the brick declares",
        ),
        (
            "[bricks.a.systems.go]\nafter_bricks = ['c']",
            "schedule.unknown_brick",
            ["a/go", "brick c"],
            "after_bricks",
        ),
        (
            "[bricks.a.systems.go]\nafter_bricks = ['b']\n[bricks.b.systems.go]\nafter_bricks = ['a']",
            "schedule.cycle",
            ["a/go", "b/go"],
            "remove one of the orders",
        ),
        (
            "[bricks.lamp.systems.show]\nphase = 'react'",
            "brick.invalid_manifest",
            ["lamp/show", "Draw"],
            "",
        ),
    ] {
        let result = plan(&select(&["a", "b", "lamp"], change)?, &bricks);
        rejected(result, code, Some("game.toml"), &words, hint)?;
    }
    Ok(())
}

#[test]
fn the_kernel_runs_the_plan_in_the_order_it_shows() -> Test {
    let steps = "[systems.b]\nphase = 'simulate'\n[systems.a]\nphase = 'simulate'\nafter = ['b']\n";
    let bricks = [brick("x", steps)?, brick("y", steps)?, brick("z", steps)?];
    let game = select(
        &["x", "y", "z"],
        "[bricks.x.systems.b]\nafter_bricks = ['z']",
    )?;
    let plan = plan(&game, &bricks)?;
    let ran: &Mutex<Vec<String>> = Box::leak(Box::default());
    for order in [["x", "y", "z"], ["z", "y", "x"], ["y", "z", "x"]] {
        let mut builder = RuntimeBuilder::new();
        let mut across = Vec::new();
        for name in order {
            builder.import(name, |brick| {
                for system in plan
                    .systems()
                    .iter()
                    .rev()
                    .filter(|system| system.brick == name)
                {
                    let label: &'static str = format!("{name}/{}", system.name).leak();
                    let mut added = brick.simulate(&system.name, move || {
                        if let Ok(mut ran) = ran.lock() {
                            ran.push(label.into());
                        }
                        Ok(())
                    });
                    for after in &system.after {
                        match after.split_once('/') {
                            Some((own, system)) if own == name => {
                                added.after(system);
                            }
                            // A brick cannot name another brick: the game sets
                            // cross-brick orders with adjust, as linking does.
                            Some((other, _)) => across.push((
                                name.to_owned(),
                                system.name.clone(),
                                other.to_owned(),
                            )),
                            None => {}
                        };
                    }
                }
            });
        }
        for (brick, system, other) in across {
            builder.adjust(&brick, &system, |system| system.after_brick(other));
        }
        builder.initialize()?.step()?;
        let ran = std::mem::take(&mut *ran.lock().map_err(|_poison| "poisoned")?);
        assert_eq!(ran, names(&plan), "imported as {order:?}");
    }
    Ok(())
}

#[test]
fn rejects_selected_planned_or_lld_written_bricks_and_ignores_unselected_ones() -> Test {
    let planned = brick("render-retro", "status = 'planned'\n")?;
    let lld_written = brick("audio", "status = 'lld-written'\n")?;
    let in_progress = brick("input", "status = 'in-progress'\n")?;
    let implemented = brick("collision", "status = 'implemented'\n")?;

    rejected(
        plan(&select(&["render-retro"], "")?, &[planned]),
        "brick.not_implemented",
        Some("game.toml"),
        &["render-retro", "1.0.0", "planned"],
        "in-progress",
    )?;

    rejected(
        plan(&select(&["audio"], "")?, &[lld_written]),
        "brick.not_implemented",
        Some("game.toml"),
        &["audio", "1.0.0", "lld-written"],
        "in-progress",
    )?;

    let available = [
        brick("render-retro", "status = 'planned'\n")?,
        brick("audio", "status = 'lld-written'\n")?,
        in_progress,
        implemented,
    ];
    let resolved = plan(&select(&["input", "collision"], "")?, &available)?;
    assert_eq!(resolved.bricks().len(), 2);
    assert!(resolved.bricks().contains_key("input"));
    assert!(resolved.bricks().contains_key("collision"));
    Ok(())
}
