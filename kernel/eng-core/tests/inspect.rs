use std::collections::BTreeMap;
use std::sync::Mutex;

use eng_core::{
    Entity, FrameCount, InspectValue, RuntimeBuilder, StartupPlan, SystemError, Tick, event,
};

event!(Damage for target { target: Entity, amount: i64 });

struct Enemy {
    hp: i64,
}

struct Zebra {
    hp: i64,
}

#[test]
fn inspect_is_deterministic_read_only_and_excludes_leaving_entities()
-> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.entity("zebra", |kind| {
        kind.at_start(Zebra { hp: 5 })
            .inspect_with(|e| BTreeMap::from([("hp".into(), InspectValue::I64(e.hp))]));
    });
    game.entity("alpha", |kind| {
        kind.at_start(Enemy { hp: 10 })
            .at_start(Enemy { hp: 3 })
            .inspect_with(|e| BTreeMap::from([("hp".into(), InspectValue::I64(e.hp))]))
            .on::<Damage>(|e, hit, me| {
                e.hp -= hit.amount;
                if e.hp <= 0 {
                    me.leave();
                }
                Ok(())
            });
    });

    let mut runtime = game.initialize()?;
    assert_eq!(runtime.tick(), Tick(0));

    let before = runtime.inspect()?;
    let again = runtime.inspect()?;
    assert_eq!(before, again);
    assert_eq!(before.len(), 3);
    // Ordered by kind name ("alpha" before "zebra"), then creation order.
    assert_eq!(before[0].kind, "alpha");
    assert_eq!(before[0].values["hp"], InspectValue::I64(10));
    assert_eq!(before[1].kind, "alpha");
    assert_eq!(before[1].values["hp"], InspectValue::I64(3));
    assert_eq!(before[2].kind, "zebra");
    assert_eq!(before[2].values["hp"], InspectValue::I64(5));

    let doomed = before[1].id;
    assert_eq!(runtime.entity_from_bits(doomed.to_bits()), Some(doomed));
    assert_eq!(runtime.entity_from_bits(0), None);
    assert_eq!(runtime.entity_kinds(), vec!["alpha", "zebra"]);

    runtime.run_with_input(FrameCount(1), |_, input| {
        input.send(Damage {
            target: doomed,
            amount: 3,
        });
    })?;
    assert_eq!(runtime.tick(), Tick(1));

    let after = runtime.inspect()?;
    assert_eq!(after.len(), 2);
    assert!(after.iter().all(|s| s.id != doomed));
    Ok(())
}

#[test]
fn inspect_preserves_null_values() -> Result<(), Box<dyn std::error::Error>> {
    struct Maybe {
        hp: Option<i64>,
    }
    let mut game = RuntimeBuilder::new();
    game.entity("maybe", |kind| {
        kind.at_start(Maybe { hp: None }).inspect_with(|m| {
            BTreeMap::from([(
                "hp".into(),
                m.hp.map_or(InspectValue::Null, InspectValue::I64),
            )])
        });
    });
    let runtime = game.initialize()?;
    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].values["hp"], InspectValue::Null);
    Ok(())
}

struct Node {
    other: Option<Entity>,
    label: i64,
}

fn node_game(log: &'static Mutex<Vec<&'static str>>) -> RuntimeBuilder {
    let mut game = RuntimeBuilder::new();
    game.import("trace", |brick| {
        brick.startup("mark", move || {
            if let Ok(mut entries) = log.lock() {
                entries.push("startup");
            }
            Ok(())
        });
    });
    game.entity("node", |kind| {
        kind.at_start(Node {
            other: None,
            label: 0,
        })
        .inspect_with(|n| {
            BTreeMap::from([
                ("label".into(), InspectValue::I64(n.label)),
                (
                    "other".into(),
                    n.other.map_or(InspectValue::Null, InspectValue::Entity),
                ),
            ])
        });
    });
    game
}

#[test]
fn startup_plan_allocates_handles_before_construction_after_startup_before_tick_zero()
-> Result<(), Box<dyn std::error::Error>> {
    let log: &'static Mutex<Vec<&'static str>> = Box::leak(Box::default());
    let mut game = node_game(log);
    game.with_startup_plan(StartupPlan::new(move |ctx| {
        if let Ok(mut entries) = log.lock() {
            entries.push("plan");
        }
        let scout = ctx.allocate("scout")?;
        let tower = ctx.allocate("tower")?;
        assert_eq!(ctx.resolver().resolve("scout"), Some(scout));
        assert_eq!(ctx.resolver().resolve("tower"), Some(tower));
        ctx.spawn_prepared(
            scout,
            "node",
            Node {
                other: Some(tower),
                label: 1,
            },
        )?;
        ctx.spawn_prepared(
            tower,
            "node",
            Node {
                other: Some(scout),
                label: 2,
            },
        )?;
        Ok(())
    }));
    let runtime = game.initialize()?;
    assert_eq!(runtime.tick(), Tick(0));
    let order = log.lock().map(|entries| entries.clone())?;
    assert_eq!(order, ["startup", "plan"]);

    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 3);
    // Kind::at_start entities are created before the startup plan runs.
    assert_eq!(snapshots[0].values["label"], InspectValue::I64(0));
    assert_eq!(snapshots[1].values["label"], InspectValue::I64(1));
    assert_eq!(snapshots[2].values["label"], InspectValue::I64(2));
    // Mutual references resolve to each other's pre-allocated handles.
    assert_eq!(
        snapshots[1].values["other"],
        InspectValue::Entity(snapshots[2].id)
    );
    assert_eq!(
        snapshots[2].values["other"],
        InspectValue::Entity(snapshots[1].id)
    );
    Ok(())
}

#[test]
fn startup_plan_resolver_iterates_every_allocation_in_sorted_order()
-> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.entity("node", |kind| {
        kind.at_start(Node {
            other: None,
            label: 0,
        });
    });
    game.with_startup_plan(StartupPlan::new(|ctx| {
        let scout = ctx.allocate("scout")?;
        let tower = ctx.allocate("tower")?;
        let wave = ctx.allocate("wave")?;
        let entries: Vec<(String, Entity)> = ctx
            .resolver()
            .iter()
            .map(|(id, entity)| (id.to_string(), entity))
            .collect();
        assert_eq!(
            entries,
            [
                ("scout".to_string(), scout),
                ("tower".to_string(), tower),
                ("wave".to_string(), wave),
            ]
        );
        for (_, entity) in entries {
            ctx.spawn_prepared(
                entity,
                "node",
                Node {
                    other: None,
                    label: 1,
                },
            )?;
        }
        Ok(())
    }));
    game.initialize()?;
    Ok(())
}

#[test]
fn startup_plan_rejects_a_second_plan() -> Result<(), Box<dyn std::error::Error>> {
    let log: &'static Mutex<Vec<&'static str>> = Box::leak(Box::default());
    let mut game = node_game(log);
    game.with_startup_plan(StartupPlan::new(|_| Ok(())));
    game.with_startup_plan(StartupPlan::new(|_| Ok(())));
    let error = game.initialize().err().ok_or("accepted two plans")?;
    assert_eq!(error.code, "runtime.duplicate_startup_plan");
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn startup_plan_rejects_unregistered_kind_and_drops_the_world_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.with_startup_plan(StartupPlan::new(|ctx| {
        let lone = ctx.allocate("lone")?;
        ctx.spawn_prepared(lone, "num", 7_i64)?;
        Ok(())
    }));
    let error = game.initialize().err().ok_or("spawned an unknown kind")?;
    assert_eq!(error.code, "startup.unknown_kind");
    for name in ["\"lone\"", "\"num\"", "i64"] {
        assert!(error.message.contains(name), "{error}");
    }
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn startup_plan_allocates_in_strictly_sorted_order() -> Result<(), Box<dyn std::error::Error>> {
    for keys in [["b", "a"], ["a", "a"]] {
        let mut game = RuntimeBuilder::new();
        game.with_startup_plan(StartupPlan::new(move |ctx| {
            for key in keys {
                ctx.allocate(key)?;
            }
            Ok(())
        }));
        let error = game.initialize().err().ok_or("accepted unsorted ids")?;
        assert_eq!(error.code, "startup.allocation_order", "{keys:?}");
    }
    Ok(())
}

#[test]
fn startup_plan_rejects_entities_allocated_but_never_constructed()
-> Result<(), Box<dyn std::error::Error>> {
    let log: &'static Mutex<Vec<&'static str>> = Box::leak(Box::default());
    let mut game = node_game(log);
    game.with_startup_plan(StartupPlan::new(|ctx| {
        ctx.allocate("lone")?;
        Ok(())
    }));
    let error = game.initialize().err().ok_or("leaked an empty entity")?;
    assert_eq!(error.code, "startup.unconstructed_entity");
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn inspect_rejects_failed_runtime() -> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.import("faulty", |brick| {
        brick.simulate("boom", |_: Tick| {
            Err(SystemError::new("test.boom", "boom", "Fix the system."))
        });
    });
    let mut runtime = game.initialize()?;
    let stopped = runtime.step().err();
    assert_eq!(stopped.map(|e| e.code), Some("runtime.system_failed"));
    assert!(runtime.is_failed());
    let err = runtime.inspect().err();
    assert_eq!(err.as_ref().map(|e| e.code), Some("runtime.failed"));
    Ok(())
}

#[test]
fn spawn_prepared_rejects_a_handle_that_is_not_pending() -> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.entity("num", |kind| {
        kind.at_start(0_i64);
    });
    game.with_startup_plan(StartupPlan::new(|ctx| {
        let one = ctx.allocate("one")?;
        ctx.spawn_prepared(one, "num", 1_i64)?;
        ctx.spawn_prepared(one, "num", 2_i64)?;
        Ok(())
    }));
    let error = game.initialize().err().ok_or("spawned one handle twice")?;
    assert_eq!(error.code, "startup.unprepared_entity");
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn a_kind_that_the_game_calls_something_else_is_not_spawned()
-> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.entity("score", |kind| {
        kind.at_start(0_i64);
    });
    game.with_startup_plan(StartupPlan::new(|ctx| {
        let one = ctx.allocate("one")?;
        ctx.spawn_prepared(one, "num", 1_i64)
    }));
    let error = game.initialize().err().ok_or("a num became a score")?;
    assert_eq!(error.code, "startup.kind_mismatch");
    for name in ["\"one\"", "\"num\"", "\"score\""] {
        assert!(error.message.contains(name), "{error}");
    }
    Ok(())
}

#[test]
fn a_restoring_startup_plan_skips_at_start_entities() -> Result<(), Box<dyn std::error::Error>> {
    let plan = |ctx: &mut eng_core::StartupContext| {
        let one = ctx.allocate("one")?;
        ctx.spawn_prepared(one, "num", 5_i64)?;
        Ok(())
    };
    // Restoring a saved world: the file already carries the at_start entity,
    // so the runtime must not create it again.
    let mut restoring = RuntimeBuilder::new();
    restoring.entity("num", |kind| {
        kind.at_start(0_i64);
    });
    restoring.with_startup_plan(StartupPlan::new(plan).restoring_world());
    assert_eq!(restoring.initialize()?.inspect()?.len(), 1);

    // Loading an authored scene keeps at_start next to the scene's entities.
    let mut authored = RuntimeBuilder::new();
    authored.entity("num", |kind| {
        kind.at_start(0_i64);
    });
    authored.with_startup_plan(StartupPlan::new(plan));
    assert_eq!(authored.initialize()?.inspect()?.len(), 2);
    Ok(())
}
