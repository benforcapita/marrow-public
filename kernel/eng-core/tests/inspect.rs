use std::collections::BTreeMap;

use eng_core::{Entity, FrameCount, InspectValue, RuntimeBuilder, SystemError, Tick, event};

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
fn inspect_rejects_failed_runtime() -> Result<(), Box<dyn std::error::Error>> {
    let mut game = RuntimeBuilder::new();
    game.import("faulty", |brick| {
        brick.simulate("boom", |_: Tick| {
            Err(SystemError::new("test.boom", "boom", "Fix the system."))
        });
    });
    let mut runtime = game.initialize()?;
    assert!(runtime.step().is_err());
    assert!(runtime.is_failed());
    let err = runtime.inspect().err();
    assert_eq!(err.as_ref().map(|e| e.code), Some("runtime.failed"));
    Ok(())
}
