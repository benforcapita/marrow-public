//! What a game hears when keys go down and up. Keys arrive through the controls,
//! as a host sends them.

use std::sync::Mutex;

use eng_brick::{ControlArgs, ControlValue, GameManifest, LinkedRuntime, link};
use eng_core::{FrameCount, RuntimeError, Tick, event};
use input::{Action, Bind, Pointer};

type Failure = Box<dyn std::error::Error>;

const GAME: &str = "[bricks.input]\nversion = \"0.1.0\"\n";
const BINDINGS: &[(&str, &str)] = &[
    ("KeyD", "right"),
    ("ArrowRight", "right"),
    ("Space", "jump"),
];

event!(
    /// Moves every binding of one action to another key.
    Rebind { action: String, key: String }
);

/// Sends its bindings on every tick.
struct Controls(Vec<(String, String)>);

/// What the entities of a test heard, and when.
#[derive(Clone, Copy)]
struct Heard(&'static Mutex<Vec<(u64, String)>>);

impl Heard {
    fn note(self, tick: Tick, what: String) {
        if let Ok(mut heard) = self.0.lock() {
            heard.push((tick.0, what));
        }
    }

    fn all(self) -> Vec<(u64, String)> {
        self.0.lock().map(|heard| heard.clone()).unwrap_or_default()
    }
}

/// `right+` just went down, `right=` is still down, `right-` just went up.
fn signed(name: &str, pressed: bool, changed: bool) -> String {
    let sign = match (pressed, changed) {
        (true, true) => '+',
        (true, false) => '=',
        (false, true) => '-',
        (false, false) => '?',
    };
    format!("{name}{sign}")
}

/// A game with one entity for each list of bindings, and one that listens.
fn game(bindings: &[&[(&str, &str)]]) -> Result<(LinkedRuntime, Heard), Failure> {
    let heard = Heard(Box::leak(Box::default()));
    let mut game = link(&GameManifest::parse("game.toml", GAME)?, &[input::brick()?])?;
    game.entity("controls", |kind| {
        kind.uses(input::NAME);
        for list in bindings {
            let list = list
                .iter()
                .map(|(key, action)| (key.to_string(), action.to_string()));
            kind.at_start(Controls(list.collect()));
        }
        kind.on(|own: &mut Controls, change: &Rebind, _| {
            for (key, action) in &mut own.0 {
                if *action == change.action {
                    key.clone_from(&change.key);
                }
            }
            Ok(())
        })
        .every_tick(|own: &Controls, me| {
            for (key, action) in &own.0 {
                me.send(Bind {
                    key: key.clone(),
                    action: action.clone(),
                });
            }
            Ok(())
        });
    });
    game.entity("listener", |kind| {
        kind.at_start(())
            .on(move |(), action: &Action, me| {
                let what = signed(&action.action, action.pressed, action.changed);
                heard.note(me.tick(), what);
                Ok(())
            })
            .on(move |(), at: &Pointer, me| {
                let what = format!("({} {} {}x{})", at.x, at.y, at.width, at.height);
                heard.note(me.tick(), what);
                Ok(())
            });
    });
    Ok((game.initialize().map_err(text)?, heard))
}

fn text(error: RuntimeError) -> String {
    format!("{error:?}")
}

fn flags(name: &str, value: &str, sign: char) -> ControlArgs {
    ControlArgs::from([
        (name.into(), ControlValue::String(value.into())),
        ("pressed".into(), ControlValue::Bool("+=".contains(sign))),
        ("changed".into(), ControlValue::Bool("+-".contains(sign))),
    ])
}

/// Queues keys such as `KeyD+ Space=` for one tick.
fn press(game: &mut LinkedRuntime, tick: u64, keys: &str) -> Result<(), Failure> {
    for word in keys.split_whitespace() {
        let (key, sign) = word.split_at(word.len() - 1);
        let sign = sign.chars().next().ok_or("no sign")?;
        game.enqueue("cap:input/key", Tick(tick), &flags("key", key, sign))?;
    }
    Ok(())
}

/// What a game hears when these keys arrive in tick 5 and nothing else does.
fn after(bindings: &[&[(&str, &str)]], keys: &str) -> Result<Vec<(u64, String)>, Failure> {
    let (mut game, heard) = game(bindings)?;
    press(&mut game, 5, keys)?;
    game.run(FrameCount(8)).map_err(text)?;
    Ok(heard.all())
}

#[test]
fn a_key_becomes_its_action_one_tick_later() -> Result<(), Failure> {
    for (keys, actions) in [
        ("KeyD+", &["right+"][..]),
        ("KeyD=", &["right="]),
        ("KeyD-", &["right-"]),
        // Two keys of one action work as one.
        ("KeyD= ArrowRight+", &["right="]),
        ("KeyD= ArrowRight-", &["right="]),
        ("KeyD- ArrowRight+", &["right="]),
        ("KeyD+ ArrowRight+", &["right+"]),
        ("KeyD- ArrowRight-", &["right-"]),
        // Actions follow the order of the bindings, not of the keys.
        ("Space+ KeyD+", &["right+", "jump+"]),
        // One key reported twice counts once, and a key that is simply up not at all.
        ("KeyD+ KeyD+", &["right+"]),
        ("KeyD?", &[]),
        ("KeyQ+", &[]),
        ("", &[]),
    ] {
        let expected: Vec<_> = actions
            .iter()
            .map(|action| (6, action.to_string()))
            .collect();
        assert_eq!(after(&[BINDINGS], keys)?, expected, "{keys}");
    }
    Ok(())
}

#[test]
fn the_same_binding_counts_once_whoever_sends_it() -> Result<(), Failure> {
    let expected = [(6, "right+".to_string())];
    assert_eq!(after(&[BINDINGS, BINDINGS], "KeyD+")?, expected);
    // One key can mean two things.
    let both = after(&[&[("KeyD", "right"), ("KeyD", "aim")]], "KeyD+")?;
    assert_eq!(both, [(6, "right+".into()), (6, "aim+".into())]);
    Ok(())
}

#[test]
fn a_key_without_any_binding_is_not_an_action() -> Result<(), Failure> {
    assert_eq!(after(&[], "KeyD+")?, []);
    Ok(())
}

#[test]
fn a_binding_can_change_while_its_key_is_down() -> Result<(), Failure> {
    let (mut game, heard) = game(&[&[("KeyD", "right")]])?;
    press(&mut game, 3, "KeyD+")?;
    for tick in 4..=9 {
        press(&mut game, tick, "KeyD= KeyF=")?;
    }
    game.run_with_input(FrameCount(9), |tick, input| {
        if tick == Tick(5) {
            input.send(Rebind {
                action: "right".into(),
                key: "KeyF".into(),
            });
        }
    })
    .map_err(text)?;
    // KeyD counts up to tick 5, KeyF from tick 6 on. Nobody hears a new press.
    let expected = ["right+", "right=", "right=", "right=", "right=", "right="];
    let expected: Vec<_> = (4..).zip(expected.map(String::from)).collect();
    assert_eq!(heard.all(), expected);

    let (mut game, heard) = self::game(&[&[("KeyD", "right")]])?;
    for tick in 3..=9 {
        press(&mut game, tick, "KeyD=")?;
    }
    game.run_with_input(FrameCount(9), |tick, input| {
        if tick == Tick(5) {
            input.send(Rebind {
                action: "right".into(),
                key: "KeyF".into(),
            });
        }
    })
    .map_err(text)?;
    // The old key just stops, without a release.
    let expected: Vec<_> = (4..=6).map(|tick| (tick, "right=".to_string())).collect();
    assert_eq!(heard.all(), expected);
    Ok(())
}

#[test]
fn an_agent_can_send_an_action_and_the_pointer_directly() -> Result<(), Failure> {
    let (mut game, heard) = game(&[BINDINGS])?;
    let jump = flags("action", "jump", '+');
    game.enqueue("cap:input/press-action", Tick(5), &jump)?;
    let place = ControlArgs::from([
        ("x".into(), ControlValue::F32(7.5)),
        ("y".into(), ControlValue::F32(9.0)),
        ("width".into(), ControlValue::U64(640)),
        ("height".into(), ControlValue::U64(360)),
    ]);
    game.enqueue("cap:input/pointer", Tick(6), &place)?;
    game.run(FrameCount(8)).map_err(text)?;
    let expected = [(5, "jump+".into()), (6, "(7.5 9 640x360)".into())];
    assert_eq!(heard.all(), expected);
    Ok(())
}

#[test]
fn a_key_that_does_not_exist_stops_the_game() -> Result<(), Failure> {
    for wrong in ["Spacebar", "keyd", "", "Unidentified"] {
        let (mut game, _) = game(&[&[("KeyD", "right"), (wrong, "jump")]])?;
        // The bindings of tick 1 are read in tick 2.
        game.step().map_err(text)?;
        let error = game.step().err().ok_or("the wrong key was accepted")?;
        let cause = error.cause.ok_or("no cause")?;
        assert_eq!(cause.code, "input.unknown_key");
        assert!(cause.message.contains(&format!("{wrong:?}")), "{cause:?}");
    }
    Ok(())
}

#[test]
fn a_key_that_does_not_exist_cannot_be_sent_either() -> Result<(), Failure> {
    let (mut game, heard) = game(&[BINDINGS])?;
    press(&mut game, 3, "Spacebar+")?;
    game.run(FrameCount(2)).map_err(text)?;
    let error = game.step().err().ok_or("the wrong key was accepted")?;
    let cause = error.cause.ok_or("no cause")?;
    assert_eq!(cause.code, "input.unknown_key");
    assert!(cause.message.contains("\"Spacebar\" was sent"), "{cause:?}");
    assert_eq!(heard.all(), []);
    Ok(())
}

/// The first bindings are sent in tick 1 and read in tick 2.
#[test]
fn a_key_that_goes_down_in_the_first_tick_is_held_and_not_new() -> Result<(), Failure> {
    let (mut game, heard) = game(&[BINDINGS])?;
    press(&mut game, 1, "KeyD+")?;
    press(&mut game, 2, "KeyD=")?;
    press(&mut game, 3, "KeyD-")?;
    game.run(FrameCount(5)).map_err(text)?;
    assert_eq!(heard.all(), [(3, "right=".into()), (4, "right-".into())]);
    Ok(())
}

#[test]
fn the_names_are_sorted_so_that_they_can_be_searched() {
    assert!(input::KEYS.is_sorted_by(|a, b| a < b));
    assert!(input::KEYS.len() > 100);
}
