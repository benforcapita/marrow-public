//! Starts games from a `game.toml` and native bricks, and rejects every way a Rust
//! brick can disagree with its own `brick.toml`.
use std::collections::BTreeMap;
use std::sync::Mutex;

use eng_brick::{
    Config, ConfigValue, GameManifest, LinkedGame, ManifestError, NativeBrick, Settings, link,
    publish,
};
use eng_core::{Brick, Entity, FrameCount, Reader, Tick, Writer};

type Test = Result<(), Box<dyn std::error::Error>>;
type Linked = Result<LinkedGame, ManifestError>;

/// What a test saw. Leaked, because a brick can hold only `Copy` settings.
type Log = &'static Mutex<Vec<String>>;

fn log(log: Log, entry: impl Into<String>) {
    if let Ok(mut entries) = log.lock() {
        entries.push(entry.into());
    }
}

fn entries(log: Log) -> Vec<String> {
    log.lock()
        .map(|mut log| std::mem::take(&mut *log))
        .unwrap_or_default()
}

fn new_log() -> Log {
    Box::leak(Box::default())
}

fn game(source: &str) -> Result<GameManifest, ManifestError> {
    GameManifest::parse("game.toml", source)
}

/// Two bricks that provide `light`. They share names and fields, but no Rust type.
macro_rules! light {
    ($module:ident, $name:literal, $brightness:literal) => {
        mod $module {
            use super::*;

            publish!(Ask { lamp: Entity });

            publish!(Shine for lamp {
                lamp: Entity,
                brightness: i64
            });

            pub fn brick() -> Result<NativeBrick, ManifestError> {
                let manifest = concat!(
                    "name = '",
                    $name,
                    "'\nversion = '1.0.0'\nprovides = ['light']\n",
                    "[capabilities.light]\nevents = ['Ask', 'Shine']\n",
                    "[config.boost]\ntype = 'i64'\ndefault = 0\n",
                    "[events.Ask.fields]\nlamp = 'entity'\n",
                    "[events.Shine.fields]\nlamp = 'entity'\nbrightness = 'i64'\n",
                    "[systems.answer]\nphase = 'simulate'\n",
                    "receives = ['",
                    $name,
                    "/Ask']\nsends = ['",
                    $name,
                    "/Shine']\n",
                );
                let register = |brick: &mut Brick, settings: &Settings| {
                    let boost = settings.i64("boost")?;
                    brick.simulate(
                        "answer",
                        move |asks: Reader<Ask>, mut out: Writer<Shine>| {
                            for ask in asks {
                                out.send(Shine {
                                    lamp: ask.lamp,
                                    brightness: $brightness + boost,
                                });
                            }
                            Ok(())
                        },
                    );
                    Ok(())
                };
                let brick = NativeBrick::new(concat!($name, "/brick.toml"), manifest, register)?;
                Ok(brick.exports::<Ask>().exports::<Shine>())
            }
        }
    };
}
light!(day, "day", 100);
light!(night, "night", 5);

publish!(
    /// Asks for light every tick, so the lamp has something to answer.
    Second {}
);

fn clock() -> Result<NativeBrick, ManifestError> {
    let manifest = "name = 'clock'\nversion = '1.0.0'\n[events.Second]\n\
        [systems.tick]\nphase = 'prepare'\nsends = ['clock/Second']";
    let clock = NativeBrick::new("clock/brick.toml", manifest, |brick, _| {
        brick.prepare("tick", |mut out: Writer<Second>| {
            out.send(Second {});
            Ok(())
        });
        Ok(())
    })?;
    Ok(clock.exports::<Second>())
}

/// Plays the same lamp with one provider. Only the `use` line names the brick.
macro_rules! play_lamp {
    ($provider:ident, $game:expr, $launch:expr) => {{
        use $provider as light;
        let seen = new_log();
        let bricks = [day::brick()?, clock()?, night::brick()?];
        let mut builder = link(&game($game)?, &bricks, $launch)?;
        builder.entity("lamp", |lamp| {
            lamp.uses("clock").at_start(0_i64);
            lamp.on(|_: &mut i64, _: &Second, me| {
                me.send(light::Ask { lamp: me.id() });
                Ok(())
            });
            lamp.on(move |brightness: &mut i64, shine: &light::Shine, me| {
                *brightness = shine.brightness;
                log(seen, format!("{} {brightness}", me.tick().0));
                Ok(())
            });
        });
        builder.initialize()?.run(FrameCount(5))?;
        entries(seen)
    }};
}

/// What a tool would offer a new game: an ordinary selection, nothing special.
const OFFERED: &str = "[bricks.clock]\nversion = '1.0.0'\n[bricks.day]\nversion = '1.0.0'\n";

#[test]
fn a_game_starts_from_its_file_and_swaps_a_provider_without_touching_the_entity() -> Test {
    let none = BTreeMap::new();
    assert_eq!(play_lamp!(day, OFFERED, &none), ["4 100", "5 100"]);
    let swapped = OFFERED.replace("day", "night");
    assert_eq!(play_lamp!(night, &swapped, &none), ["4 5", "5 5"]);
    Ok(())
}

#[test]
fn an_entity_that_listens_to_the_provider_left_out_stops_the_start() -> Test {
    eng_core::event!(Dusk {});
    let start = |selected: &str, with_day: bool| -> Result<_, Box<dyn std::error::Error>> {
        let source = OFFERED.replace("day", selected);
        // With or without the other provider at hand.
        let mut bricks = vec![clock()?, night::brick()?];
        if with_day {
            bricks.push(day::brick()?);
        }
        let mut builder = link(&game(&source)?, &bricks, &BTreeMap::new())?;
        builder.entity("lamp", |lamp| {
            // Events of the game's own need no brick.
            lamp.on(|_: &mut i64, _: &Dusk, _| Ok(()));
            lamp.on(|_: &mut i64, _: &day::Shine, _| Ok(()));
        });
        Ok(builder.initialize())
    };
    start("day", true)??;
    for with_day in [true, false] {
        let error = start("night", with_day)?.err();
        let error = error.ok_or("the lamp waits for nothing")?;
        assert_eq!(error.code, "entity.unknown_event");
        for word in ["lamp", "day::Shine"] {
            assert!(error.message.contains(word), "{error}");
        }
    }
    Ok(())
}

#[test]
fn config_reaches_the_brick_and_launch_beats_the_game() -> Test {
    let source = format!("{OFFERED}config = {{ boost = 7 }}");
    let none = BTreeMap::new();
    assert_eq!(play_lamp!(day, &source, &none), ["4 107", "5 107"]);
    let launch = Config::from([("boost".into(), ConfigValue::I64(-100))]);
    let launch = BTreeMap::from([("day".into(), launch)]);
    assert_eq!(play_lamp!(day, &source, &launch), ["4 0", "5 0"]);
    Ok(())
}

#[test]
fn every_setting_type_reaches_a_system() -> Test {
    let manifest = "name = 'a'\nversion = '1.0.0'\n[systems.show]\nphase = 'startup'\n\
        [config.flag]\ntype = 'bool'\ndefault = true\n\
        [config.big]\ntype = 'u64'\ndefault = '18446744073709551615'\n\
        [config.low]\ntype = 'i64'\ndefault = -9223372036854775808\n\
        [config.word]\ntype = 'string'\ndefault = 'hello'";
    let seen = new_log();
    let brick = NativeBrick::new("a.toml", manifest, move |brick, settings| {
        let (flag, big) = (settings.bool("flag")?, settings.u64("big")?);
        let (low, word) = (settings.i64("low")?, settings.text("word")?);
        brick.startup("show", move || {
            log(seen, format!("{flag} {big} {low} {word}"));
            Ok(())
        });
        Ok(())
    })?;
    let game = game("[bricks.a]\nversion = '1.0.0'")?;
    link(&game, &[brick], &BTreeMap::new())?.initialize()?;
    let expected = format!("true {} {} hello", u64::MAX, i64::MIN);
    assert_eq!(entries(seen), [expected]);
    Ok(())
}

/// A brick called `name` with two ordered systems in one phase.
fn stepper(name: &'static str, seen: Log) -> Result<NativeBrick, ManifestError> {
    let manifest = format!(
        "name = '{name}'\nversion = '1.0.0'\n[systems.first]\nphase = 'simulate'\n\
        [systems.second]\nphase = 'simulate'\nafter = ['first']"
    );
    NativeBrick::new(name, &manifest, move |brick, _| {
        let note = |system: &'static str| {
            move |tick: Tick| {
                log(seen, format!("{} {name}/{system}", tick.0));
                Ok(())
            }
        };
        brick.simulate("first", note("first"));
        brick.simulate("second", note("second")).after("first");
        Ok(())
    })
}

#[test]
fn the_games_phases_and_order_reach_the_kernel() -> Test {
    let seen = new_log();
    let plain = "[bricks.a]\nversion = '1.0.0'\n[bricks.b]\nversion = '1.0.0'\n";
    for (change, expected) in [
        ("", ["1 a/first", "1 a/second", "1 b/first", "1 b/second"]),
        (
            "[bricks.a.systems.first]\nafter_bricks = ['b']",
            ["1 b/first", "1 b/second", "1 a/first", "1 a/second"],
        ),
        (
            "[bricks.b.systems.first]\nphase = 'prepare'",
            ["1 b/first", "1 a/first", "1 a/second", "1 b/second"],
        ),
        (
            "[bricks.a.systems.second]\nafter = []\nphase = 'prepare'",
            ["1 a/second", "1 a/first", "1 b/first", "1 b/second"],
        ),
    ] {
        let bricks = [stepper("b", seen)?, stepper("a", seen)?];
        let builder = link(
            &game(&format!("{plain}{change}"))?,
            &bricks,
            &BTreeMap::new(),
        )?;
        builder.initialize()?.step()?;
        assert_eq!(entries(seen), expected, "{change}");
    }
    Ok(())
}

publish!(Hit {
    enemy: Entity,
    damage: i64
});

publish!(Miss {});

const GUN: &str = "name = 'gun'
version = '1.0.0'
[config.power]
type = 'i64'
default = 1
[events.Hit.fields]
enemy = 'entity'
damage = 'i64'
[events.Miss]
[systems.load]
phase = 'simulate'
[systems.fire]
phase = 'simulate'
receives = ['gun/Miss']
sends = ['gun/Hit']
after = ['load']
";

fn fire(misses: Reader<Miss>, _: Writer<Hit>) -> Result<(), eng_core::SystemError> {
    misses.read();
    Ok(())
}

fn idle() -> Result<(), eng_core::SystemError> {
    Ok(())
}

fn gun(brick: &mut Brick, settings: &Settings) -> Result<(), ManifestError> {
    settings.i64("power")?;
    brick.simulate("load", idle);
    brick.simulate("fire", fire).after("load");
    Ok(())
}

fn only(brick: Result<NativeBrick, ManifestError>) -> Linked {
    let name = "[bricks.gun]\nversion = '1.0.0'";
    link(&game(name)?, &[brick?], &BTreeMap::new())
}

/// Links a brick that exports both events, with a changed manifest or registration.
fn armed(
    manifest: &str,
    register: impl Fn(&mut Brick, &Settings) -> Result<(), ManifestError> + 'static,
) -> Linked {
    let brick = NativeBrick::new("gun/brick.toml", manifest, register);
    only(brick.map(|brick| brick.exports::<Hit>().exports::<Miss>()))
}

fn mismatch(result: Linked, words: &[&str]) -> Test {
    let error = result.err().ok_or_else(|| format!("accepted {words:?}"))?;
    assert_eq!(error.code, "brick.contract_mismatch", "{error}");
    assert_eq!(error.file.as_deref(), Some("gun/brick.toml"), "{error}");
    assert!(!error.hint.is_empty());
    for word in words {
        assert!(error.message.contains(word), "{word}: {error}");
    }
    Ok(())
}

#[test]
fn a_manifest_that_differs_from_the_rust_brick_is_rejected() -> Test {
    armed(GUN, gun)?.initialize()?;
    for (from, to, words) in [
        ("damage = 'i64'", "damage = 'u64'", ["Hit", "damage"]),
        ("damage = 'i64'", "harm = 'i64'", ["Hit", "harm"]),
        ("damage = 'i64'\n", "", ["Hit", "damage"]),
        (
            "[events.Miss]",
            "[events.Miss]\n[events.Jam]",
            ["Jam", "does not export"],
        ),
        (
            "[systems.load]",
            "[systems.aim]\nphase = 'react'\n[systems.load]",
            ["aim", "not register"],
        ),
        (
            "[systems.load]\nphase = 'simulate'",
            "[systems.load]\nphase = 'prepare'",
            ["load", "Prepare"],
        ),
        ("after = ['load']", "", ["fire", "load"]),
        ("receives = ['gun/Miss']", "", ["fire", "receives"]),
        (
            "receives = ['gun/Miss']",
            "receives = ['gun/Miss', 'gun/Hit']",
            ["fire", "receives"],
        ),
        (
            "sends = ['gun/Hit']",
            "sends = ['gun/Miss']",
            ["fire", "sends"],
        ),
        ("[config.power]", "[config.force]", ["config.power", "i64"]),
        (
            "type = 'i64'\ndefault = 1",
            "type = 'bool'\ndefault = true",
            ["config.power", "i64"],
        ),
    ] {
        assert_eq!(GUN.matches(from).count(), 1, "{from}");
        mismatch(armed(&GUN.replace(from, to), gun), &words)?;
    }
    let undeclared = GUN
        .replace("[events.Miss]\n", "")
        .replace("receives = ['gun/Miss']\n", "");
    mismatch(armed(&undeclared, gun), &["Miss", "not declared"])
}

#[test]
fn a_rust_brick_that_differs_from_its_manifest_is_rejected() -> Test {
    let extra = armed(GUN, |brick, settings| {
        brick.react("reload", idle);
        gun(brick, settings)
    });
    mismatch(extra, &["reload", "not declared"])?;
    let double = armed(GUN, |brick, settings| {
        brick.simulate("load", idle);
        gun(brick, settings)
    });
    mismatch(double, &["load", "twice"])?;

    let new = || NativeBrick::new("gun/brick.toml", GUN, gun);
    let twice = new()?.exports::<Hit>().exports::<Hit>().exports::<Miss>();
    mismatch(only(Ok(twice)), &["Hit", "twice"])?;
    let quiet = new()?.exports::<Hit>();
    mismatch(only(Ok(quiet)), &["Miss", "does not export"])?;
    let foreign = armed(GUN, |brick, _| {
        brick.simulate("load", |_: Reader<day::Shine>| Ok(()));
        brick.simulate("fire", fire).after("load");
        Ok(())
    });
    mismatch(foreign, &["load", "Shine", "does not export"])
}

#[test]
fn a_field_named_after_a_keyword_matches_its_plain_name() -> Test {
    publish!(Notice { r#type: i64 });
    let manifest = "name = 'gun'\nversion = '1.0.0'\n[events.Notice.fields]\ntype = 'i64'";
    let brick = NativeBrick::new("gun/brick.toml", manifest, |_, _| Ok(()));
    only(brick.map(|brick| brick.exports::<Notice>()))?.initialize()?;
    let _ = Notice { r#type: 1 }.r#type;
    Ok(())
}

#[test]
fn two_bricks_cannot_share_an_event_type() -> Test {
    let brick = |name: &str| {
        let manifest = format!("name = '{name}'\nversion = '1.0.0'\n[events.Second]");
        let file = format!("{name}/brick.toml");
        let brick = NativeBrick::new(&file, &manifest, |_, _| Ok(()));
        brick.map(|brick| brick.exports::<Second>())
    };
    let game = game("[bricks.ant]\nversion = '1.0.0'\n[bricks.gun]\nversion = '1.0.0'")?;
    let result = link(&game, &[brick("ant")?, brick("gun")?], &BTreeMap::new());
    mismatch(result, &["ant", "gun", "Second"])
}

#[test]
fn nothing_runs_when_one_brick_does_not_match() -> Test {
    let seen = new_log();
    let good = "name = 'ant'\nversion = '1.0.0'\n[systems.wake]\nphase = 'startup'";
    let good = NativeBrick::new("ant.toml", good, move |brick, _| {
        brick.startup("wake", move || {
            log(seen, "ran");
            Ok(())
        });
        Ok(())
    })?;
    let bad = NativeBrick::new("gun/brick.toml", GUN, gun)?;
    let game = game("[bricks.ant]\nversion = '1.0.0'\n[bricks.gun]\nversion = '1.0.0'")?;
    let bricks = [good, bad];
    mismatch(link(&game, &bricks, &BTreeMap::new()), &["Hit"])?;
    assert!(entries(seen).is_empty());
    Ok(())
}

#[test]
fn an_unselected_brick_is_never_registered() -> Test {
    let seen = new_log();
    let spare = NativeBrick::new("a.toml", "name = 'a'\nversion = '1.0.0'", move |_, _| {
        log(seen, "registered");
        Ok(())
    })?;
    link(&game("")?, &[spare], &BTreeMap::new())?.initialize()?;
    assert!(entries(seen).is_empty());
    Ok(())
}
