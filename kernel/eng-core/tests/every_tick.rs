//! An entity can speak on a tick that brought it no event.

use std::sync::Mutex;

use eng_core::{
    Entity, FrameCount, Me, Reader, RuntimeBuilder, RuntimeError, SystemError, Tick, event,
};

event!(Move {});
event!(Leave {});
event!(Born { x: i64 });
event!(Draw { x: i64 });
event!(Note for hero { hero: Entity });

struct Hero {
    x: i64,
}

type Outcome = Result<(), SystemError>;

fn speak(hero: &Hero, me: &mut Me) -> Outcome {
    me.send(Draw { x: hero.x });
    Ok(())
}

/// A game of heroes, and what a draw after each tick saw.
fn seen(
    heroes: &[i64],
    ticks: u64,
    mut input: impl FnMut(Tick, &mut eng_core::TickInput<'_>),
) -> Result<Vec<Vec<i64>>, RuntimeError> {
    let log: &'static Mutex<Vec<Vec<i64>>> = Box::leak(Box::default());
    let mut game = RuntimeBuilder::new();
    game.import("render", |brick| {
        brick.draw("present", move |draws: Reader<Draw>| {
            if let Ok(mut log) = log.lock() {
                log.push(draws.read().iter().map(|draw| draw.x).collect());
            }
            Ok(())
        });
    });
    game.entity("hero", |kind| {
        // Listed first on purpose: it still runs after every reaction.
        kind.every_tick(speak);
        for x in heroes {
            kind.at_start(Hero { x: *x });
        }
        kind.create_on(|born: &Born| Hero { x: born.x })
            .on(|hero: &mut Hero, _: &Move, _| {
                hero.x += 1;
                Ok(())
            })
            .on(|_: &mut Hero, _: &Leave, me| {
                me.leave();
                Ok(())
            });
    });
    let mut runtime = game.initialize()?;
    for _ in 0..ticks {
        runtime.run_with_input(FrameCount(1), &mut input)?;
        runtime.draw()?;
    }
    Ok(log.lock().map(|log| log.clone()).unwrap_or_default())
}

#[test]
fn a_still_entity_speaks_on_every_tick() -> Result<(), RuntimeError> {
    assert_eq!(
        seen(&[1], 4, |_, _| {})?,
        [vec![1], vec![1], vec![1], vec![1]]
    );
    Ok(())
}

#[test]
fn it_speaks_after_its_reactions_wherever_it_is_listed() -> Result<(), RuntimeError> {
    let seen = seen(&[1], 5, |tick, input| {
        if tick == Tick(3) {
            input.send(Move {});
        }
    })?;
    assert_eq!(seen, [vec![1], vec![1], vec![2], vec![2], vec![2]]);
    Ok(())
}

#[test]
fn entities_speak_in_the_order_they_were_created() -> Result<(), RuntimeError> {
    assert_eq!(seen(&[7, 3, 5], 2, |_, _| {})?[1], [7, 3, 5]);
    Ok(())
}

#[test]
fn it_is_silent_in_the_tick_it_leaves_and_speaks_after_the_tick_it_appears()
-> Result<(), RuntimeError> {
    let leaving = seen(&[1], 5, |tick, input| {
        if tick == Tick(3) {
            input.send(Leave {});
        }
    })?;
    assert_eq!(leaving, [vec![1], vec![1], vec![], vec![], vec![]]);
    let born = seen(&[], 6, |tick, input| {
        if tick == Tick(3) {
            input.send(Born { x: 9 });
        }
    })?;
    // Created in tick 3, speaks in tick 4 and is drawn after it.
    assert_eq!(born, [vec![], vec![], vec![], vec![9], vec![9], vec![9]]);
    Ok(())
}

#[test]
fn a_kind_speaks_in_the_order_it_was_told_to_and_stops_when_it_leaves() -> Result<(), RuntimeError>
{
    let said: &'static Mutex<Vec<(u64, &str)>> = Box::leak(Box::default());
    let say = move |tick: Tick, word| {
        if let Ok(mut said) = said.lock() {
            said.push((tick.0, word));
        }
    };
    let mut game = RuntimeBuilder::new();
    game.entity("hero", |kind| {
        kind.at_start(Hero { x: 1 })
            .every_tick(move |_, me| {
                say(me.tick(), "first");
                if me.tick() == Tick(2) {
                    me.leave();
                }
                Ok(())
            })
            .every_tick(move |_, me| {
                say(me.tick(), "second");
                Ok(())
            });
    });
    game.initialize()?.run(FrameCount(3))?;
    let said = said.lock().map(|said| said.clone()).unwrap_or_default();
    assert_eq!(said, [(1, "first"), (1, "second"), (2, "first")]);
    Ok(())
}

#[test]
fn an_entity_that_only_speaks_can_leave_and_names_itself() -> Result<(), RuntimeError> {
    let mut game = RuntimeBuilder::new();
    game.entity("hero", |kind| {
        kind.at_start(Hero { x: 1 }).every_tick(|_: &Hero, me| {
            me.send(Note { hero: me.id() });
            if me.tick() == Tick(2) {
                me.leave();
            }
            Ok(())
        });
    });
    let mut runtime = game.initialize()?;
    runtime.run(FrameCount(2))?;
    assert_eq!(runtime.inspect()?.len(), 0);
    Ok(())
}

#[test]
fn its_failure_stops_the_game() -> Result<(), RuntimeError> {
    let mut game = RuntimeBuilder::new();
    game.entity("hero", |kind| {
        kind.at_start(Hero { x: 1 }).every_tick(|_: &Hero, _| {
            Err(SystemError::new(
                "hero.mute",
                "cannot speak",
                "Fix the hero.",
            ))
        });
    });
    let mut runtime = game.initialize()?;
    let failure = runtime.run(FrameCount(1)).err();
    let error = failure.as_ref().map(|error| error.code);
    let cause = failure
        .and_then(|error| error.cause)
        .map(|cause| cause.code);
    assert_eq!(
        (error, cause),
        (Some("runtime.entity_failed"), Some("hero.mute"))
    );
    assert!(runtime.is_failed());
    Ok(())
}
