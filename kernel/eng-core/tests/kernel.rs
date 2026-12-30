//! One kernel rule per test, through the public API. The testing suite covers
//! how bricks and entities work together.
use std::sync::Mutex;

use eng_core::*;

type Outcome = Result<(), SystemError>;
type Test = Result<(), Box<dyn std::error::Error>>;

/// What a test saw. It is leaked and shared by reference, so a system can write to
/// it without holding any memory of its own.
struct Log<T: 'static>(&'static Mutex<Vec<T>>);
impl<T> Clone for Log<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Log<T> {}
impl<T> Default for Log<T> {
    fn default() -> Self {
        Self(Box::leak(Box::default()))
    }
}

event!(
    #[derive(Clone, Copy, Debug, PartialEq)]
    Number { value: u64 }
);

event!(Hit for enemy { enemy: Entity, damage: i64 });

event!(Hurt for enemy { enemy: Entity, left: i64 });

event!(
    /// Asks every enemy who it is.
    Roll {}
);
event!(Here {
    enemy: Entity,
    health: i64
});

event!(Spawn { health: i64 });

struct Enemy {
    health: i64,
}

fn log<T: Send>(log: &Log<T>, value: T) {
    if let Ok(mut entries) = log.0.lock() {
        entries.push(value);
    }
}

fn entries<T: Clone>(log: &Log<T>) -> Vec<T> {
    log.0
        .lock()
        .map(|entries| entries.clone())
        .unwrap_or_default()
}

fn failure(builder: RuntimeBuilder) -> Result<RuntimeError, &'static str> {
    builder.initialize().err().ok_or("the game started")
}

/// A game with one brick.
fn brick(register: impl FnOnce(&mut Brick)) -> RuntimeBuilder {
    let mut builder = RuntimeBuilder::new();
    builder.import("test", register);
    builder
}

/// Registers a system in the slot of a tick phase, as a brick does by picking
/// the method. Bricks cannot rephase afterwards; only the game can.
fn in_phase<'a, M>(
    brick: &'a mut Brick,
    phase: Phase,
    name: impl Into<String>,
    system: impl System<M>,
) -> Recommended<'a> {
    match phase {
        Phase::Prepare => brick.prepare(name, system),
        Phase::Simulate => brick.simulate(name, system),
        Phase::React => brick.react(name, system),
    }
}

fn broken() -> Outcome {
    let hint = "Fix it.";
    Err(SystemError::new("fixture.failure", "Intentional.", hint))
}

const PHASES: [Phase; 3] = [Phase::Prepare, Phase::Simulate, Phase::React];

/// Asks every enemy each tick, and hits whoever answered in the ticks given, in
/// order. It keeps no list: it knows only what arrived this tick. Enemies with
/// more than `spare` health are left alone.
fn attack(builder: &mut RuntimeBuilder, hits: &'static [(u64, i64)], spare: i64) {
    builder.import("attack", |brick| {
        brick.prepare("ask", |mut out: Writer<Roll>| {
            out.send(Roll {});
            Ok(())
        });
        brick.simulate(
            "hit",
            move |tick: Tick, here: Reader<Here>, mut out: Writer<Hit>| {
                for (_, damage) in hits.iter().filter(|hit| hit.0 == tick.0) {
                    for answer in here.read().iter().filter(|here| here.health <= spare) {
                        out.send(Hit {
                            enemy: answer.enemy,
                            damage: *damage,
                        });
                    }
                }
                Ok(())
            },
        );
    });
}

/// An enemy that notes each step it takes.
fn enemy(kind: &mut Kind<Enemy>, seen: &Log<(u64, &'static str, i64)>) {
    let (hurt, died) = (*seen, *seen);
    kind.uses("attack")
        .on(|enemy: &mut Enemy, _: &Roll, me| {
            me.send(Here {
                enemy: me.id(),
                health: enemy.health,
            });
            Ok(())
        })
        .on(move |enemy: &mut Enemy, hit: &Hit, me| {
            enemy.health -= hit.damage;
            log(&hurt, (me.tick().0, "hurt", enemy.health));
            me.send(Hurt {
                enemy: me.id(),
                left: enemy.health,
            });
            Ok(())
        })
        .on(move |_: &mut Enemy, hurt: &Hurt, me| {
            if hurt.left <= 0 {
                log(&died, (me.tick().0, "died", hurt.left));
                me.leave();
            }
            Ok(())
        });
}

// A brick's exported event, written the way a brick writes it: no game would
// select its brick, so sending it must be loud.
eng_brick::publish!(LeftOut {});
eng_brick::publish!(Selected {});

#[test]
fn expect_exports_accumulates_across_calls() -> Test {
    let mut builder = RuntimeBuilder::new();
    builder.expect_exports([EventType::of::<LeftOut>()]);
    builder.expect_exports([]);
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 });
        kind.on(|_: &mut Enemy, _: &LeftOut, _| Ok(()));
    });
    builder.initialize()?.run(FrameCount(1))?;
    Ok(())
}

/// A game that selected no bricks, so nothing is exported.
fn without_bricks() -> RuntimeBuilder {
    let mut builder = RuntimeBuilder::new();
    builder.expect_exports([]);
    builder
}

#[test]
fn an_entity_sending_an_event_no_selected_brick_exports_is_loud() -> Test {
    let mut builder = without_bricks();
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 });
        kind.on(|_: &mut Enemy, _: &Roll, me| {
            me.send(LeftOut {});
            Ok(())
        });
    });
    let mut runtime = builder.initialize()?;
    let error = runtime
        .run_with_input(FrameCount(1), |tick, input| {
            if tick == Tick(1) {
                input.send(Roll {});
            }
        })
        .err()
        .ok_or("the game ran")?;
    assert_eq!(error.code, "entity.unknown_event");
    assert!(error.message.contains("LeftOut"), "{error}");
    assert_eq!(error.tick, Some(Tick(1)));
    let cause = error.cause.ok_or("no cause")?;
    assert_eq!(cause.code, "entity.unknown_event");
    let (file, line) = cause.location.ok_or("no file and line")?;
    assert!(file.ends_with("kernel.rs"), "{file}");
    let written = include_str!("kernel.rs").lines().nth(line as usize - 1);
    assert!(
        written
            .ok_or("no such line")?
            .contains("me.send(LeftOut {})")
    );
    assert!(matches!(runtime.step(), Err(error) if error.code == "runtime.failed"));
    Ok(())
}

#[test]
fn a_selected_event_does_not_hide_one_that_no_brick_exports() -> Test {
    let mut builder = without_bricks();
    builder.expect_exports([EventType::of::<Selected>()]);
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 }).every_tick(|_, me| {
            me.send(Selected {});
            me.send(Selected {});
            if me.tick() == Tick(2) {
                me.send(LeftOut {});
            }
            Ok(())
        });
    });
    let mut runtime = builder.initialize()?;
    runtime.run(FrameCount(1))?;
    let error = runtime.step().err().ok_or("the game ran")?;
    assert_eq!(error.code, "entity.unknown_event");
    assert!(error.message.contains("LeftOut"), "{error}");
    Ok(())
}

/// The first mistake is reported, not one that it led to.
#[test]
fn nothing_reacts_after_an_event_that_no_selected_brick_exports() -> Test {
    let reacted: &'static Mutex<Vec<&str>> = Box::leak(Box::default());
    let note = move |name| {
        if let Ok(mut reacted) = reacted.lock() {
            reacted.push(name);
        }
    };
    let mut builder = without_bricks();
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 });
        kind.at_start(Enemy { health: 2 });
        kind.on(move |_: &mut Enemy, _: &Roll, me| {
            note("send");
            me.send(LeftOut {});
            Err(SystemError::new("enemy.late", "too late", "None."))
        });
        kind.on(move |_: &mut Enemy, _: &Roll, _| {
            note("second reaction");
            Ok(())
        });
        kind.create_on(move |_: &Roll| {
            note("create");
            Enemy { health: 3 }
        });
    });
    let mut runtime = builder.initialize()?;
    let error = runtime
        .run_with_input(FrameCount(1), |_, input| input.send(Roll {}))
        .err()
        .ok_or("the game ran")?;
    assert_eq!(error.code, "entity.unknown_event");
    assert_eq!(error.system.as_deref(), Some("enemy"));
    assert_eq!(error.tick, Some(Tick(1)));
    let reacted = reacted.lock().map_err(|error| error.to_string())?;
    assert_eq!(*reacted, ["send"]);
    Ok(())
}

#[test]
fn a_host_sending_an_event_no_selected_brick_exports_is_loud() -> Test {
    let mut runtime = without_bricks().initialize()?;
    let error = runtime
        .run_with_input(FrameCount(3), |_, input| input.send(LeftOut {}))
        .err()
        .ok_or("the game ran")?;
    assert_eq!(error.code, "input.unknown_event");
    assert!(error.message.contains("LeftOut"), "{error}");
    // The send happens while tick 1 is supplied, so the error belongs to it.
    assert_eq!(error.tick, Some(Tick(1)));
    let cause = error.cause.ok_or("no cause")?;
    assert_eq!(cause.code, "input.unknown_event");
    let (file, line) = cause.location.ok_or("no file and line")?;
    assert!(file.ends_with("kernel.rs"), "{file}");
    let written = include_str!("kernel.rs").lines().nth(line as usize - 1);
    assert!(
        written
            .ok_or("no such line")?
            .contains("input.send(LeftOut {})")
    );
    Ok(())
}

#[test]
fn a_hit_the_lost_health_and_the_death_take_three_ticks() -> Test {
    let seen = Log::default();
    let mut builder = RuntimeBuilder::new();
    attack(&mut builder, &[(5, 1)], 9);
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 });
        enemy(kind, &seen);
    });
    builder.initialize()?.run(FrameCount(9))?;
    // Sent in tick 5.
    assert_eq!(entries(&seen), [(6, "hurt", 0), (7, "died", 0)]);
    Ok(())
}

#[test]
fn hits_that_arrive_together_are_handled_in_order_and_kill_once() -> Test {
    let seen = Log::default();
    let mut builder = RuntimeBuilder::new();
    // Two of the first three are deadly. One more lands in the tick the enemy dies,
    // and one after that.
    attack(&mut builder, &[(5, 1), (5, 4), (5, 1), (6, 7), (7, 9)], 9);
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 2 });
        enemy(kind, &seen);
    });
    builder.initialize()?.run(FrameCount(12))?;
    let expected = [
        (6, "hurt", 1),
        (6, "hurt", -3),
        (6, "hurt", -4),
        (7, "hurt", -11),
        (7, "died", -3),
    ];
    assert_eq!(entries(&seen), expected);
    Ok(())
}

#[test]
fn an_entity_changes_only_itself() -> Test {
    let seen = Log::default();
    let (healths, targets) = (seen, Log::<Entity>::default());
    let mut builder = brick(|brick| {
        brick.startup("ask", |mut out: Writer<Roll>| {
            out.send(Roll {});
            Ok(())
        });
        brick.simulate(
            "hit the second",
            move |here: Reader<Here>, mut out: Writer<Hit>, mut number: Writer<Number>| {
                if let Some(second) = here.read().get(1) {
                    log(&targets, second.enemy);
                    out.send(Hit {
                        enemy: second.enemy,
                        damage: 5,
                    });
                    number.send(Number { value: 0 });
                }
                Ok(())
            },
        );
    });
    builder.entity("enemy", |kind| {
        for health in [10, 20, 30] {
            kind.at_start(Enemy { health });
        }
        kind.on(|enemy: &mut Enemy, _: &Roll, me| {
            me.send(Here {
                enemy: me.id(),
                health: enemy.health,
            });
            Ok(())
        });
        kind.on(|enemy: &mut Enemy, hit: &Hit, _| {
            enemy.health -= hit.damage;
            Ok(())
        });
        // Reaches all of them, in the order they were created.
        kind.on(move |enemy: &mut Enemy, _: &Number, _| {
            log(&healths, enemy.health);
            Ok(())
        });
    });
    // The same event names an enemy, so another kind never hears of it.
    let wrong = seen;
    builder.entity("door", |kind| {
        kind.at_start('d');
        kind.on(move |_: &mut char, _: &Hit, _| {
            log(&wrong, -1);
            Ok(())
        });
    });
    builder.initialize()?.run(FrameCount(5))?;
    assert_eq!(entries(&targets).len(), 1);
    assert_eq!(entries(&seen), [10, 15, 30]);
    Ok(())
}

#[test]
fn the_runtime_creates_an_entity_that_takes_part_from_the_next_tick() -> Test {
    let seen = Log::default();
    let mut builder = brick(|brick| {
        brick.simulate(
            "order one",
            |tick: Tick, mut spawn: Writer<Spawn>, mut roll: Writer<Roll>| {
                if tick == Tick(1) {
                    spawn.send(Spawn { health: 7 });
                }
                roll.send(Roll {});
                Ok(())
            },
        );
    });
    let answered = seen;
    builder.entity("enemy", |kind| {
        kind.create_on(|spawn: &Spawn| Enemy {
            health: spawn.health,
        });
        kind.on(move |enemy: &mut Enemy, _: &Roll, me| {
            log(&answered, (me.tick().0, enemy.health));
            Ok(())
        });
    });
    builder.initialize()?.run(FrameCount(4))?;
    // Ordered in tick 1, created in tick 2.
    assert_eq!(entries(&seen), [(3, 7), (4, 7)]);
    Ok(())
}

#[test]
fn an_event_for_a_gone_entity_never_reaches_a_new_one() -> Test {
    let seen = Log::default();
    let mut builder = RuntimeBuilder::new();
    // The refills have more health, so every hit is for the first enemy.
    attack(&mut builder, &[(3, 1), (6, 1)], 1);
    builder.import("refill", |brick| {
        brick.simulate("again", |tick: Tick, mut out: Writer<Spawn>| {
            if tick.0 > 3 {
                out.send(Spawn { health: 100 });
            }
            Ok(())
        });
    });
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 });
        kind.create_on(|spawn: &Spawn| Enemy {
            health: spawn.health,
        });
        enemy(kind, &seen);
    });
    builder.initialize()?.run(FrameCount(12))?;
    assert_eq!(entries(&seen), [(4, "hurt", 0), (5, "died", 0)]);
    Ok(())
}

#[test]
fn entities_answer_by_reaction_then_event_then_age() -> Test {
    let seen = Log::default();
    let mut builder = brick(|brick| {
        brick.startup("ask", |mut roll: Writer<Roll>, mut spawn: Writer<Spawn>| {
            roll.send(Roll {});
            spawn.send(Spawn { health: 1 });
            spawn.send(Spawn { health: 2 });
            Ok(())
        });
        brick.simulate("read", move |numbers: Reader<Number>| {
            numbers
                .read()
                .iter()
                .for_each(|number| log(&seen, number.value));
            Ok(())
        });
    });
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 10 });
        kind.at_start(Enemy { health: 20 });
        kind.on(|enemy: &mut Enemy, spawn: &Spawn, me| {
            me.send(Number {
                value: (enemy.health + spawn.health) as u64,
            });
            Ok(())
        });
        kind.on(|enemy: &mut Enemy, _: &Roll, me| {
            me.send(Number {
                value: enemy.health as u64,
            });
            Ok(())
        });
    });
    builder.initialize()?.run(FrameCount(2))?;
    assert_eq!(entries(&seen), [11, 21, 12, 22, 10, 20]);
    Ok(())
}

#[test]
fn definition_order_never_changes_the_game() -> Test {
    let play = |turned: bool| -> Result<Vec<(u64, u64)>, RuntimeError> {
        let seen = Log::default();
        let mut builder = brick(|brick| {
            brick.startup("ask", |mut out: Writer<Roll>| {
                out.send(Roll {});
                Ok(())
            });
            brick.simulate("read", move |tick: Tick, numbers: Reader<Number>| {
                for number in numbers {
                    log(&seen, (tick.0, number.value));
                }
                Ok(())
            });
        });
        let first = |builder: &mut RuntimeBuilder| {
            builder.entity("a", |kind| {
                kind.at_start(1_u8).on(|_: &mut u8, _: &Roll, me| {
                    me.send(Number { value: 1 });
                    Ok(())
                });
            });
        };
        if !turned {
            first(&mut builder);
        }
        builder.entity("b", |kind| {
            kind.at_start(2_u16).on(|_: &mut u16, _: &Roll, me| {
                me.send(Number { value: 2 });
                Ok(())
            });
        });
        if turned {
            first(&mut builder);
        }
        builder.initialize()?.run(FrameCount(3))?;
        Ok(entries(&seen))
    };
    assert_eq!(play(false)?, [(2, 1), (2, 2)]);
    assert_eq!(play(true)?, play(false)?);
    Ok(())
}

#[test]
fn unclear_kinds_are_rejected_before_startup() -> Test {
    let mut absent = brick(|_| {});
    absent.entity("enemy", |kind: &mut Kind<Enemy>| {
        kind.uses("test").uses("missing");
    });
    let error = failure(absent)?;
    assert_eq!(error.code, "entity.unknown_brick");
    assert!(error.message.contains("enemy") && error.message.contains("missing"));

    let mut name = RuntimeBuilder::new();
    name.entity("enemy", |_: &mut Kind<Enemy>| {});
    name.entity("enemy", |_: &mut Kind<u8>| {});
    assert_eq!(failure(name)?.code, "entity.duplicate_kind");

    let mut values = RuntimeBuilder::new();
    values.entity("enemy", |_: &mut Kind<Enemy>| {});
    values.entity("boss", |_: &mut Kind<Enemy>| {});
    assert_eq!(failure(values)?.code, "entity.duplicate_kind");
    Ok(())
}

#[test]
fn independent_systems_run_by_name_whatever_the_import_order() -> Test {
    let play = |bricks: [&'static str; 3], systems: [&'static str; 3]| {
        let seen = Log::default();
        let mut builder = RuntimeBuilder::new();
        for name in bricks {
            builder.import(name, |brick| {
                for system in systems {
                    let note = move || {
                        log(&seen, format!("{name}/{system}"));
                        Ok(())
                    };
                    brick.startup(format!("{system} at start"), note);
                    for phase in PHASES {
                        let mut added =
                            in_phase(brick, phase, format!("{system} in {phase:?}"), note);
                        // An order the brick asks for beats the names.
                        if system == "early" {
                            added.after(format!("late in {phase:?}"));
                        }
                    }
                    brick.draw(format!("{system} drawn"), note);
                }
            });
        }
        let mut game = builder.initialize()?;
        game.step()?;
        game.draw()?;
        Ok::<_, RuntimeError>(entries(&seen))
    };
    let free = ["early", "late", "middle"];
    let ordered = ["late", "early", "middle"];
    let expected: Vec<_> = [free, ordered, ordered, ordered, free]
        .iter()
        .flat_map(|systems| ["a", "b", "c"].map(|brick| systems.map(|s| format!("{brick}/{s}"))))
        .flatten()
        .collect();
    for bricks in [["a", "b", "c"], ["b", "c", "a"], ["c", "b", "a"]] {
        for systems in [free, ordered, ["middle", "late", "early"]] {
            assert_eq!(play(bricks, systems)?, expected, "{bricks:?} {systems:?}");
        }
    }
    Ok(())
}

#[test]
fn a_brick_never_hears_itself() -> Test {
    let code = |register: &dyn Fn(&mut Brick)| failure(brick(register)).map(|error| error.code);
    // One system that reads what it writes.
    let single = code(&|brick| {
        brick.simulate("count", |_: Reader<Number>, _: Writer<Number>| Ok(()));
    });
    assert_eq!(single?, "brick.sends_to_itself");
    // Split across two systems of one brick.
    let split = code(&|brick| {
        brick.simulate("send", |_: Writer<Number>| Ok(()));
        brick.react("read", |_: Reader<Number>| Ok(()));
    });
    assert_eq!(split?, "brick.sends_to_itself");
    // Even into the draw slot.
    let drawn = code(&|brick| {
        brick.simulate("send", |_: Writer<Number>| Ok(()));
        brick.draw("read", |_: Reader<Number>| Ok(()));
    });
    let error = failure(brick(|brick| {
        brick.simulate("send", |_: Writer<Number>| Ok(()));
        brick.draw("read", |_: Reader<Number>| Ok(()));
    }))?;
    assert_eq!(drawn?, "brick.sends_to_itself");
    assert_eq!(error.system.as_deref(), Some("test/read"));
    for part in ["test/read", "test/send", "Number"] {
        assert!(error.message.contains(part), "{error}");
    }
    // Two bricks exchanging the same event are fine, and so is an entity
    // answering an event its own kind sent: that memory is the game's.
    let mut pair = RuntimeBuilder::new();
    pair.import("sender", |brick| {
        brick.simulate("send", |_: Writer<Number>| Ok(()));
    });
    pair.import("reader", |brick| {
        brick.simulate("read", |_: Reader<Number>| Ok(()));
    });
    pair.initialize()?;
    Ok(())
}

#[test]
fn two_senders_of_one_event_need_an_order() -> Test {
    // One sender, one reader, in different bricks: no order needed.
    let mut pair = RuntimeBuilder::new();
    pair.import("sender", |brick| {
        brick.simulate("b", |_: Writer<Number>| Ok(()));
    });
    pair.import("reader", |brick| {
        brick.simulate("a", |_: Reader<Number>| Ok(()));
    });
    pair.initialize()?;
    let senders = |ordered: bool| {
        brick(|brick| {
            brick.simulate("a", |_: Writer<Number>| Ok(()));
            let mut b = brick.simulate("b", |_: Writer<Number>| Ok(()));
            if ordered {
                b.after("a");
            }
        })
    };
    senders(true).initialize()?;
    let error = failure(senders(false))?;
    assert_eq!(error.code, "ecs.ambiguous_order");
    for part in ["test/a", "test/b", "Number"] {
        assert!(error.message.contains(part), "{error}");
    }
    Ok(())
}

#[test]
fn one_system_cannot_send_the_same_event_twice() -> Test {
    let error = failure(brick(|brick| {
        brick.simulate("x", |_: Writer<Number>, _: Writer<Number>| Ok(()));
    }))?;
    assert_eq!(error.code, "ecs.conflicting_access", "{error}");
    assert_eq!(error.system.as_deref(), Some("test/x"));
    Ok(())
}

#[test]
fn wrong_names_and_circles_are_rejected_before_startup() -> Test {
    let ran = Log::default();
    let code = |register: &dyn Fn(&mut Brick)| {
        failure(brick(|brick| {
            brick.startup("start", move || {
                log(&ran, ());
                Ok(())
            });
            register(brick);
        }))
        .map(|error| error.code)
    };
    let idle = || -> Outcome { Ok(()) };
    let unknown_system = code(&|b| {
        b.simulate("a", idle).after("missing");
    });
    assert_eq!(unknown_system?, "schedule.unknown_system");
    // A brick cannot call after_brick: the type does not offer it. The game
    // can, and naming a brick the game did not import is rejected.
    let mut named = brick(|brick| {
        brick.simulate("a", idle);
    });
    named.adjust("test", "a", |system| system.after_brick("missing"));
    let error = failure(named)?;
    assert_eq!(error.code, "schedule.unknown_brick");
    assert!(error.message.contains("missing"));
    let twice = code(&|b| {
        b.simulate("a", idle);
        b.simulate("a", idle);
    });
    assert_eq!(twice?, "schedule.duplicate_system");
    let circle = code(&|b| {
        b.simulate("a", idle).after("b");
        b.simulate("b", idle).after("a");
    });
    assert_eq!(circle?, "schedule.cycle");
    assert!(entries(&ran).is_empty());

    let mut same = brick(|_| {});
    same.import("test", |_| {});
    assert_eq!(failure(same)?.code, "runtime.duplicate_brick");
    Ok(())
}

#[test]
fn a_startup_or_draw_system_cannot_move_to_a_tick_phase() -> Test {
    let mut startup = brick(|brick| {
        brick.startup("rise", || Ok(()));
    });
    startup.adjust("test", "rise", |system| system.phase(Phase::Simulate));
    // The rejected move leaves nothing behind.
    assert_eq!(startup.systems()[0].placement().slot, Slot::Startup);
    let error = failure(startup)?;
    assert_eq!(error.code, "schedule.fixed_phase");
    assert!(error.message.contains("test/rise"), "{error}");

    let mut draw = brick(|brick| {
        brick.draw("paint", || Ok(()));
    });
    draw.adjust("test", "paint", |system| system.phase(Phase::Prepare));
    assert_eq!(failure(draw)?.code, "schedule.fixed_phase");

    // Between the tick phases the game is free to move a system.
    let mut tick = brick(|brick| {
        brick.simulate("move", || Ok(()));
    });
    tick.adjust("test", "move", |system| system.phase(Phase::React));
    tick.initialize()?;

    // Adjusting a system that does not exist is loud, not silent.
    let mut missing = brick(|brick| {
        brick.simulate("move", || Ok(()));
    });
    missing.adjust("test", "typo", |system| system.unordered());
    let error = failure(missing)?;
    assert_eq!(error.code, "schedule.unknown_system");
    assert!(error.message.contains("test/typo"), "{error}");
    Ok(())
}

#[test]
fn an_order_across_phases_must_agree_with_them() -> Test {
    let start = |first: Phase, second: Phase| {
        brick(|brick| {
            in_phase(brick, first, "a", || Ok(()));
            in_phase(brick, second, "b", || Ok(())).after("a");
        })
        .initialize()
    };
    start(Phase::Prepare, Phase::React)?;
    let error = start(Phase::React, Phase::Prepare).err().ok_or("started")?;
    assert_eq!(error.code, "schedule.later_phase");
    Ok(())
}

#[test]
fn every_phase_reads_an_event_once_on_the_next_tick() -> Test {
    // Sent in any phase, an event reaches no later phase of the same tick.
    for sender in PHASES {
        let start = |seen: &Log<(u64, Slot, Vec<Number>)>| {
            let mut builder = RuntimeBuilder::new();
            builder.import("test", |brick| {
                brick.startup("first", |mut out: Writer<Number>| {
                    out.send(Number { value: 10 });
                    out.send(Number { value: 20 });
                    Ok(())
                });
                in_phase(
                    brick,
                    sender,
                    "send",
                    |tick: Tick, mut out: Writer<Number>| {
                        if tick == Tick(1) {
                            out.send(Number { value: 30 });
                        }
                        Ok(())
                    },
                );
            });
            builder.import("watcher", |brick| {
                for phase in PHASES {
                    let seen = *seen;
                    let read = move |tick: Tick, events: Reader<Number>| {
                        log(&seen, (tick.0, phase.into(), events.read().to_vec()));
                        Ok(())
                    };
                    in_phase(brick, phase, format!("read {phase:?}"), read);
                }
            });
            builder.initialize()
        };
        let (batch, stepped) = (Log::default(), Log::default());
        let (mut a, mut b) = (start(&batch)?, start(&stepped)?);
        b.step()?;
        a.run(FrameCount(3))?;
        b.run(FrameCount(2))?;
        assert_eq!(entries(&batch), entries(&stepped));
        let expected: Vec<_> = [
            vec![Number { value: 10 }, Number { value: 20 }],
            vec![Number { value: 30 }],
            vec![],
        ]
        .into_iter()
        .zip(1..)
        .flat_map(|(events, tick)| PHASES.map(|phase| (tick, Slot::from(phase), events.clone())))
        .collect();
        assert_eq!(entries(&batch), expected, "sent in {sender:?}");
    }
    Ok(())
}

#[test]
fn drawing_reads_what_the_latest_tick_sent_however_often_it_runs() -> Test {
    let seen = Log::default();
    let mut builder = RuntimeBuilder::new();
    builder.import("counter", |brick| {
        brick.startup("first", |mut out: Writer<Number>| {
            out.send(Number { value: 9 });
            Ok(())
        });
        brick.react("send", |tick: Tick, mut out: Writer<Number>| {
            out.send(Number { value: tick.0 });
            Ok(())
        });
    });
    builder.import("screen", |brick| {
        for name in ["sound", "sparks"] {
            brick.draw(name, move |events: Reader<Number>| {
                let numbers: Vec<_> = events.read().iter().map(|number| number.value).collect();
                log(&seen, numbers);
                Ok(())
            });
        }
    });
    let mut game = builder.initialize()?;
    // Ticks before each drawing: none, one, none, three, one. Two drawings of
    // one tick match, and each shows only what the latest tick sent.
    for ticks in [0, 1, 0, 3, 1] {
        game.run(FrameCount(ticks))?;
        game.draw()?;
        game.draw()?;
    }
    let expected: [&[u64]; 5] = [&[9], &[1], &[1], &[4], &[5]];
    let both: Vec<_> = expected
        .iter()
        .flat_map(|events| {
            [
                events.to_vec(),
                events.to_vec(),
                events.to_vec(),
                events.to_vec(),
            ]
        })
        .collect();
    assert_eq!(entries(&seen), both);
    Ok(())
}

#[test]
fn drawing_does_not_wait_for_the_next_tick_and_everyone_else_does() -> Test {
    let (drawn, phases, entity) = (Log::default(), Log::default(), Log::default());
    let mut builder = brick(|brick| {
        brick.react("send", |tick: Tick, mut out: Writer<Number>| {
            out.send(Number { value: tick.0 });
            Ok(())
        });
    });
    builder.import("reader", |brick| {
        for phase in PHASES {
            in_phase(
                brick,
                phase,
                format!("read {phase:?}"),
                move |tick: Tick, events: Reader<Number>| {
                    for number in events.read() {
                        log(&phases, (tick.0, number.value));
                    }
                    Ok(())
                },
            );
        }
        brick.draw("read", move |tick: Tick, events: Reader<Number>| {
            for number in events.read() {
                log(&drawn, (tick.0, number.value));
            }
            Ok(())
        });
    });
    builder.entity("listener", |kind| {
        kind.at_start(()).on(move |(), number: &Number, me| {
            log(&entity, (me.tick().0, number.value));
            Ok(())
        });
    });
    let mut game = builder.initialize()?;
    for _ in 0..4 {
        game.step()?;
        game.draw()?;
    }
    assert_eq!(entries(&drawn), [(1, 1), (2, 2), (3, 3), (4, 4)]);
    let next = [(2, 1), (3, 2), (4, 3)];
    assert_eq!(entries(&entity), next);
    assert_eq!(entries(&phases), next.map(|seen| [seen; 3]).concat());
    Ok(())
}

#[test]
fn what_the_host_sends_reaches_the_tick_and_not_the_drawing() -> Test {
    let (drawn, read) = (Log::default(), Log::default());
    let mut builder = brick(|brick| {
        let keep = move |seen: Log<(u64, u64)>| {
            move |tick: Tick, events: Reader<Number>| {
                for number in events.read() {
                    log(&seen, (tick.0, number.value));
                }
                Ok(())
            }
        };
        brick.prepare("read", keep(read));
        brick.draw("draw", keep(drawn));
    });
    builder.import("counter", |brick| {
        brick.react("send", |tick: Tick, mut out: Writer<Number>| {
            if tick == Tick(1) {
                out.send(Number { value: 9 });
            }
            Ok(())
        });
    });
    let mut game = builder.initialize()?;
    for _ in 0..5 {
        game.run_with_input(FrameCount(1), |tick, input| {
            if tick == Tick(3) {
                input.send(Number { value: 7 });
            }
        })?;
        game.draw()?;
    }
    assert_eq!(entries(&read), [(2, 9), (3, 7)]);
    assert_eq!(entries(&drawn), [(1, 9)]);
    Ok(())
}

#[test]
fn a_failed_drawing_keeps_its_own_error() -> Test {
    let mut builder = brick(|brick| {
        brick.react("send", |mut out: Writer<Number>| {
            out.send(Number { value: 1 });
            Ok(())
        });
    });
    builder.import("screen", |brick| {
        brick.draw("fail", |_: Reader<Number>| broken());
    });
    let mut game = builder.initialize()?;
    game.step()?;
    let first = game.draw().err().ok_or("the drawing passed")?;
    let cause = first.cause.ok_or("the drawing lost its cause")?;
    assert_eq!(
        (first.code, first.tick),
        ("runtime.system_failed", Some(Tick(1)))
    );
    assert_eq!(cause.code, broken().err().ok_or("broken() passed")?.code);
    for again in [game.draw(), game.step().map(drop)] {
        assert_eq!(again.err().map(|error| error.code), Some("runtime.failed"));
    }
    Ok(())
}

#[test]
fn a_frame_does_not_depend_on_earlier_drawings() -> Test {
    let frames = Log::<Vec<u64>>::default();
    let build = || {
        let mut builder = RuntimeBuilder::new();
        builder.import("counter", |brick| {
            brick.react("send", |tick: Tick, mut out: Writer<Number>| {
                out.send(Number { value: tick.0 });
                Ok(())
            });
        });
        builder.import("screen", |brick| {
            brick.draw("copy", move |events: Reader<Number>| {
                let numbers = events.read().iter().map(|number| number.value).collect();
                log(&frames, numbers);
                Ok(())
            });
        });
        builder.initialize()
    };
    // Draws after ticks 1 and 3.
    let mut early = build()?;
    early.run(FrameCount(1))?;
    early.draw()?;
    early.run(FrameCount(2))?;
    early.draw()?;
    // Draws only after tick 3.
    let mut late = build()?;
    late.run(FrameCount(3))?;
    late.draw()?;
    let frames = entries(&frames);
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[1], frames[2], "the tick-3 frames match");
    Ok(())
}

#[test]
fn a_failing_system_stops_later_systems_and_entities() -> Test {
    let ran = Log::default();
    let (late, react, entity) = (ran, ran, ran);
    let mut builder = brick(|brick| {
        brick.startup("ask", |mut out: Writer<Roll>| {
            out.send(Roll {});
            Ok(())
        });
        brick.simulate("fail", broken);
        brick
            .simulate("late", move || {
                log(&late, "simulate");
                Ok(())
            })
            .after("fail");
        brick.react("react", move || {
            log(&react, "react");
            Ok(())
        });
    });
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 });
        kind.on(move |_: &mut Enemy, _: &Roll, _| {
            log(&entity, "entity");
            Ok(())
        });
    });
    let mut game = builder.initialize()?;
    let error = game.run(FrameCount(2)).err().ok_or("the game went on")?;
    assert_eq!(
        (error.slot, error.tick),
        (Some(Slot::Simulate), Some(Tick(1)))
    );
    assert!(matches!(game.run(FrameCount(0)), Err(error) if error.code == "runtime.failed"));
    assert!(entries(&ran).is_empty());
    Ok(())
}

#[test]
fn a_failing_entity_stops_the_game_and_is_named() -> Test {
    let mut builder = brick(|brick| {
        brick.startup("ask", |mut out: Writer<Roll>| {
            out.send(Roll {});
            Ok(())
        });
    });
    builder.entity("enemy", |kind| {
        kind.at_start(Enemy { health: 1 });
        kind.on(|_: &mut Enemy, _: &Roll, _| broken());
    });
    let mut game = builder.initialize()?;
    let error = game.run(FrameCount(2)).err().ok_or("the game went on")?;
    assert_eq!(error.code, "runtime.entity_failed");
    assert_eq!(error.system.as_deref(), Some("enemy"));
    assert_eq!((error.slot, error.tick), (None, Some(Tick(1))));
    let cause = error.cause.ok_or("no cause")?;
    assert_eq!(cause.code, "fixture.failure");
    assert!(cause.location.is_some());
    assert!(matches!(game.step(), Err(error) if error.code == "runtime.failed"));
    Ok(())
}

#[test]
fn a_startup_failure_returns_no_game() -> Test {
    let error = failure(brick(|brick| {
        brick.startup("fail", broken);
    }))?;
    assert_eq!(
        (error.slot, error.tick),
        (Some(Slot::Startup), Some(Tick(0)))
    );
    Ok(())
}

#[test]
fn bricks_are_heard_before_entities_and_both_before_the_host() -> Test {
    let seen = Log::default();
    let mut builder = RuntimeBuilder::new();
    builder.import("input", |brick| {
        brick.simulate("send", |mut roll: Writer<Roll>, mut out: Writer<Number>| {
            roll.send(Roll {});
            out.send(Number { value: 1 });
            Ok(())
        });
    });
    builder.import("output", |brick| {
        brick.react("read", move |tick: Tick, numbers: Reader<Number>| {
            if tick == Tick(3) {
                numbers
                    .into_iter()
                    .for_each(|number| log(&seen, number.value));
            }
            Ok(())
        });
    });
    builder.entity("enemy", |kind| {
        kind.at_start(0_u8).on(|_: &mut u8, _: &Roll, me| {
            me.send(Number { value: 2 });
            Ok(())
        });
    });
    let host = |_, input: &mut TickInput| input.send(Number { value: 3 });
    builder.initialize()?.run_with_input(FrameCount(3), host)?;
    assert_eq!(entries(&seen), [1, 2, 3]);
    Ok(())
}

#[test]
fn a_panic_stops_the_game_for_good() -> Test {
    let mut game = brick(|brick| {
        brick.simulate("burst", || {
            std::panic::resume_unwind(Box::new("on purpose"))
        });
    })
    .initialize()?;
    let burst = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| game.step()));
    let payload = burst.err().and_then(|panic| panic.downcast::<&str>().ok());
    assert_eq!(payload.map(|text| *text), Some("on purpose"));
    assert!(matches!(game.step(), Err(error) if error.code == "runtime.failed"));
    Ok(())
}

#[test]
fn restoring_a_saved_world_skips_brick_startup_systems() -> Test {
    let build = || {
        let mut builder = brick(|brick| {
            brick.startup("seed", |mut out: Writer<Roll>| {
                out.send(Roll {});
                Ok(())
            });
        });
        builder.entity("enemy", |kind| {
            kind.create_on(|_: &Roll| Enemy { health: 1 });
        });
        builder
    };
    let plan = |ctx: &mut StartupContext| {
        let saved = ctx.allocate("saved")?;
        ctx.spawn_prepared(saved, "enemy", Enemy { health: 9 })?;
        Ok(())
    };
    // Loading an authored scene: startup runs, the event fires, and tick 1
    // creates the entity next to the saved one.
    let mut authored = build();
    authored.with_startup_plan(StartupPlan::new(plan));
    let mut runtime = authored.initialize()?;
    runtime.step()?;
    assert_eq!(runtime.inspect()?.len(), 2);

    // Restoring a saved world: startup never runs again, the event never
    // fires, and the file's copy stays the only one.
    let mut restoring = build();
    restoring.with_startup_plan(StartupPlan::new(plan).restoring_world());
    let mut runtime = restoring.initialize()?;
    runtime.step()?;
    assert_eq!(runtime.inspect()?.len(), 1);
    Ok(())
}

#[test]
fn restoring_a_saved_world_drops_unused_at_start_values() -> Test {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Tracked(Arc<AtomicUsize>);
    impl Drop for Tracked {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let dropped = Arc::new(AtomicUsize::new(0));
    let mut game = RuntimeBuilder::new();
    let queued = Tracked(Arc::clone(&dropped));
    game.entity("ghost", move |kind| {
        kind.at_start(queued);
    });
    let plan = |ctx: &mut StartupContext| {
        let saved = ctx.allocate("saved")?;
        ctx.spawn_prepared(saved, "ghost", Tracked(Arc::new(AtomicUsize::new(0))))?;
        Ok(())
    };
    game.with_startup_plan(StartupPlan::new(plan).restoring_world());
    let runtime = game.initialize()?;
    assert_eq!(
        dropped.load(Ordering::Relaxed),
        1,
        "the unused at_start value must drop before startup returns"
    );
    assert_eq!(runtime.inspect()?.len(), 1, "only the saved entity lives");
    Ok(())
}
