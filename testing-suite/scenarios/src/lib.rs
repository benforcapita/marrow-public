//! Puts the test bricks and entities together. Each scenario is a small game that
//! tests the kernel through how they interact. Every game starts from a game.toml
//! through `link`, as a real game does.

pub mod commands;
pub mod deep;
mod entities;
pub mod gallery;
pub mod gpu;
pub mod retro;
mod walk;

use eng_brick::{GameManifest, LinkedGame, LinkedRuntime, NativeBrick, link};
use eng_core::{Event, FrameCount, Phase, Slot};
use testing_checker::{self as checker, Totals};
use testing_collision as collision;
use testing_environment::{Environment, Picture};
use testing_faulty as faulty;
use testing_screen as screen;
use testing_spawner as spawner;
use testing_weapon as weapon;

type Verdict = Result<(), String>;

fn always_run() -> Option<&'static str> {
    None
}

fn windowed_skip_reason() -> Option<&'static str> {
    (!gpu::windowed_proof_enabled()).then_some("set ENG_WINDOWED_PROOF=1 to run")
}

pub struct Scenario {
    pub name: &'static str,
    pub run: fn() -> Verdict,
    pub skip_reason: fn() -> Option<&'static str>,
}

/// Every scenario of the suite.
pub const ALL: &[Scenario] = &[
    Scenario {
        name: "a fight counts every kill once",
        run: fight,
        skip_reason: always_run,
    },
    Scenario {
        name: "drawing never changes the game",
        run: drawing,
        skip_reason: always_run,
    },
    Scenario {
        name: "two drawings of one tick are the same picture",
        run: same_picture_twice,
        skip_reason: always_run,
    },
    Scenario {
        name: "bricks work in any phase the game picks",
        run: any_phase,
        skip_reason: always_run,
    },
    Scenario {
        name: "a failing brick stops the game",
        run: failing_brick,
        skip_reason: always_run,
    },
    Scenario {
        name: "a failing entity stops the game",
        run: failing_entity,
        skip_reason: always_run,
    },
    Scenario {
        name: "input moves what the frame shows",
        run: gpu::input_moves_the_frame,
        skip_reason: always_run,
    },
    Scenario {
        name: "a simulation-only run never touches the GPU",
        run: gpu::simulation_only_never_touches_the_gpu,
        skip_reason: always_run,
    },
    Scenario {
        name: "a missing adapter fails closed offscreen",
        run: gpu::a_missing_adapter_fails_closed,
        skip_reason: always_run,
    },
    Scenario {
        name: "the frame survives device loss",
        run: gpu::the_frame_survives_device_loss,
        skip_reason: always_run,
    },
    Scenario {
        name: "a 2D game shows the right pixels",
        run: retro::a_2d_game_shows_the_right_pixels,
        skip_reason: always_run,
    },
    Scenario {
        name: "drawing a 2D game changes nothing",
        run: retro::drawing_a_2d_game_changes_nothing,
        skip_reason: always_run,
    },
    Scenario {
        name: "a 3D game shows light, fog and depth",
        run: retro::a_3d_game_shows_light_fog_and_depth,
        skip_reason: always_run,
    },
    Scenario {
        name: "drawing a 3D game changes nothing",
        run: retro::drawing_a_3d_game_changes_nothing,
        skip_reason: always_run,
    },
    Scenario {
        name: "a window survives resize, suspension and a clean close",
        run: gpu::windowed_lifecycle,
        skip_reason: windowed_skip_reason,
    },
    Scenario {
        name: "a game plays in a window at two sizes",
        run: retro::a_game_plays_in_a_window,
        skip_reason: windowed_skip_reason,
    },
    Scenario {
        name: "a played game records when the window closes or the game fails",
        run: retro::a_played_game_records_when_the_window_closes_or_the_game_fails,
        skip_reason: windowed_skip_reason,
    },
];

const TICKS: u64 = 70;
/// Per target: two bullets hit together, a third lands in the tick it dies and a
/// fourth after it left. The last shot meets nothing and flies out of range.
const FIGHT: Totals = Totals {
    hits: 24,
    late: 3,
    deaths: 3,
    score: 3,
};

/// The fight, as a game.toml a real game could ship.
const GAME: &str = r#"
[bricks.spawner]
version = "1.0.0"

[bricks.weapon]
version = "1.0.0"

[bricks.collision]
version = "1.0.0"

[bricks.screen]
version = "1.0.0"

[bricks.checker]
version = "1.0.0"
"#;

/// Adds the faulty brick to the game.
const FAULTY: &str = "\n[bricks.faulty]\nversion = \"1.0.0\"\n";

struct Game {
    runtime: LinkedRuntime,
    environment: Environment,
}

fn text<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

/// The five bricks of the test game.
fn standard_bricks(environment: &Environment) -> Result<Vec<NativeBrick>, String> {
    [
        spawner::brick,
        weapon::brick,
        collision::brick,
        screen::brick,
        checker::brick,
    ]
    .iter()
    .map(|make| make(environment).map_err(text))
    .collect()
}

/// Links a game.toml with bricks and the entities of the test game. `change`
/// may add bricks.
fn link_game(
    toml: &str,
    change: impl FnOnce(Vec<NativeBrick>) -> Result<Vec<NativeBrick>, String>,
) -> Result<(LinkedGame, Environment), String> {
    let environment = Environment::default();
    let bricks = change(standard_bricks(&environment)?)?;
    let manifest = GameManifest::parse("game.toml", toml).map_err(text)?;
    let mut linked = link(&manifest, &bricks).map_err(text)?;
    entities::define(&mut linked, &environment);
    Ok((linked, environment))
}

/// Initializes the standard fight game as a `LinkedRuntime` for host control
/// and inspection tests.
pub fn linked_fight() -> Result<LinkedRuntime, String> {
    Ok(game(GAME, Ok)?.runtime)
}

fn game(
    toml: &str,
    change: impl FnOnce(Vec<NativeBrick>) -> Result<Vec<NativeBrick>, String>,
) -> Result<Game, String> {
    let (linked, environment) = link_game(toml, change)?;
    let runtime = linked.initialize().map_err(text)?;
    Ok(Game {
        runtime,
        environment,
    })
}

fn standard() -> Result<Game, String> {
    game(GAME, Ok)
}

/// Plays to the last tick, drawing after every `ticks` ticks if given.
fn play(mut game: Game, draw_every: Option<u64>) -> Result<Environment, String> {
    let batch = draw_every.unwrap_or(TICKS);
    let mut left = TICKS;
    while left > 0 {
        let ticks = batch.min(left);
        game.runtime.run(FrameCount(ticks)).map_err(text)?;
        if draw_every.is_some() {
            game.runtime.draw().map_err(text)?;
        }
        left -= ticks;
    }
    checker::finished(&game.environment, TICKS, FIGHT)?;
    Ok(game.environment)
}

fn fight() -> Verdict {
    play(standard()?, Some(1)).map(drop)
}

/// The fight as text, one line per tick.
pub fn watch() -> Result<Vec<String>, String> {
    let pictures = play(standard()?, Some(1))?.pictures();
    let line = |picture: &Picture| {
        let marks = "x".repeat(picture.marks);
        format!("{:>3} {} {marks}", picture.tick, picture.line)
    };
    Ok(pictures.iter().map(line).collect())
}

fn drawing() -> Verdict {
    let never = play(standard()?, None)?;
    for every in [1, 3, 7] {
        checker::same_game(&never, &play(standard()?, Some(every))?)?;
    }
    // Draw before the first tick, then twice per tick: both drawings of a tick
    // show the same latest tick, and the game does not change.
    let mut twice = standard()?;
    twice.runtime.draw().map_err(text)?;
    for _ in 0..TICKS {
        twice.runtime.step().map_err(text)?;
        twice.runtime.draw().map_err(text)?;
        twice.runtime.draw().map_err(text)?;
    }
    checker::finished(&twice.environment, TICKS, FIGHT)?;
    checker::same_game(&never, &twice.environment)
}

/// A redraw of one tick shows exactly the same picture, and the fight still
/// adds up.
fn same_picture_twice() -> Verdict {
    let mut game = standard()?;
    for _ in 0..TICKS {
        game.runtime.step().map_err(text)?;
        game.runtime.draw().map_err(text)?;
        game.runtime.draw().map_err(text)?;
    }
    checker::finished(&game.environment, TICKS, FIGHT)?;
    check_redraws(&game.environment.pictures())
}

fn check_redraws(pictures: &[Picture]) -> Verdict {
    if pictures.is_empty() {
        return Err("no pictures were drawn".into());
    }
    if !pictures.len().is_multiple_of(2) {
        return Err(format!("an odd number of pictures: {}", pictures.len()));
    }
    for pair in pictures.chunks_exact(2) {
        if pair[0] != pair[1] {
            return Err(format!("two drawings of one tick differ: {:?}", pair[0]));
        }
    }
    Ok(())
}

fn phase_name(phase: Phase) -> String {
    format!("{phase:?}").to_lowercase()
}

/// Events wait for the next tick and entities act when all phases are done, so
/// the phase of a brick changes nothing. The game picks phases in game.toml.
fn any_phase() -> Verdict {
    let first = play(standard()?, None)?;
    let phases = [Phase::Prepare, Phase::Simulate, Phase::React];
    for spawner_phase in phases {
        for weapon_phase in phases {
            for collision_phase in phases {
                let mut toml = GAME.to_string();
                for (brick, systems, phase) in [
                    ("spawner", ["call", "raise"].as_slice(), spawner_phase),
                    (
                        "weapon",
                        ["fly", "fire", "burst", "aim"].as_slice(),
                        weapon_phase,
                    ),
                    ("collision", ["ask", "compare"].as_slice(), collision_phase),
                ] {
                    for system in systems {
                        toml.push_str(&format!(
                            "\n[bricks.{brick}.systems.{system}]\nphase = \"{}\"\n",
                            phase_name(phase)
                        ));
                    }
                }
                let result = game(&toml, Ok)
                    .and_then(|other| play(other, Some(1)))
                    .and_then(|other| checker::same_game(&first, &other));
                result.map_err(|error| {
                    format!("{spawner_phase:?}, {weapon_phase:?}, {collision_phase:?}: {error}")
                })?;
            }
        }
    }
    Ok(())
}

fn failing_brick() -> Verdict {
    let names = ["faulty/fail", faulty::CODE, "lib.rs"];
    for phase in [Phase::Prepare, Phase::Simulate, Phase::React] {
        let toml = format!(
            "{GAME}{FAULTY}\n[bricks.faulty.systems.fail]\nphase = \"{}\"\n",
            phase_name(phase)
        );
        let mut game = game(&toml, |mut bricks| {
            bricks.push(faulty::brick().map_err(text)?);
            Ok(bricks)
        })?;
        let result = game.runtime.run(FrameCount(TICKS));
        let at = Some((Some(phase.into()), faulty::TICK));
        checker::stopped(result, "runtime.system_failed", at, &names)?;
        checker::stopped(game.runtime.step(), "runtime.failed", None, &[])?;
        checker::stopped(game.runtime.draw(), "runtime.failed", None, &[])?;
    }
    let toml = format!("{GAME}{FAULTY}");
    let mut game = game(&toml, |mut bricks| {
        bricks.push(faulty::brick_drawing().map_err(text)?);
        Ok(bricks)
    })?;
    game.runtime.run(FrameCount(faulty::TICK)).map_err(text)?;
    let at = Some((Some(Slot::Draw), faulty::TICK));
    checker::stopped(game.runtime.draw(), "runtime.system_failed", at, &names)?;
    checker::stopped(game.runtime.step(), "runtime.failed", None, &[])
}

/// Goes off when the first shot is fired.
struct Mine;

fn failing_entity() -> Verdict {
    fn explode<E: Event>(_: &mut Mine, _: &E, me: &mut eng_core::Me) -> faulty::Outcome {
        faulty::fail(me.tick(), 5)
    }
    let (mut linked, _) = link_game(GAME, Ok)?;
    linked.entity("mine", |kind| {
        kind.at_start(Mine).on(explode::<weapon::Fired>);
    });
    let mut runtime = linked.initialize().map_err(text)?;
    let result = runtime.run(FrameCount(TICKS));
    let names = ["mine", faulty::CODE, "lib.rs"];
    checker::stopped(result, "runtime.entity_failed", Some((None, 5)), &names)?;
    checker::stopped(runtime.step(), "runtime.failed", None, &[])
}

#[cfg(test)]
mod tests {
    use super::{Picture, check_redraws};

    #[test]
    fn redraw_check_rejects_no_pictures() {
        assert_eq!(check_redraws(&[]), Err("no pictures were drawn".into()));
    }

    #[test]
    fn redraw_check_rejects_different_contents_at_the_same_tick() {
        let first = Picture {
            tick: 1,
            line: "x.".into(),
            marks: 1,
        };
        let changed_line = Picture {
            line: ".x".into(),
            ..first.clone()
        };
        let changed_marks = Picture {
            marks: 2,
            ..first.clone()
        };
        for (field, second) in [("line", changed_line), ("marks", changed_marks)] {
            let error = check_redraws(&[first.clone(), second]).err();
            assert!(
                error.is_some_and(|text| text.starts_with("two drawings of one tick differ")),
                "accepted different {field} at the same tick"
            );
        }
    }
}
