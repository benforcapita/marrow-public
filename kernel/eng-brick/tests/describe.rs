use std::collections::BTreeMap;

use eng_brick::{ControlArgs, ControlValue, FieldType, GameManifest, NativeBrick, link, publish};
use eng_core::{InspectValue, SystemError, Tick};

publish!(Gust { force: i64 });

struct Flag {
    lean: i64,
}

#[test]
fn control_bus_describe_and_linked_runtime_inspect() -> Result<(), Box<dyn std::error::Error>> {
    let source = r#"
name = "wind"
version = "0.1.0"
provides = ["weather"]

[capabilities.weather]
events = ["Gust"]
controls = ["gust"]

[events.Gust]
fields = { force = "i64" }

[controls.gust]
effect = "write"
event = "Gust"
params = { force = "i64" }
"#;
    let native = NativeBrick::new("wind.toml", source, |_| Ok(()))?
        .exports::<Gust>()
        .writes::<Gust>("gust");
    let game_manifest = GameManifest::parse("game.toml", "[bricks.wind]\nversion = \"0.1.0\"\n")?;

    let mut linked = link(&game_manifest, &[native])?;
    linked.entity("flag", |kind| {
        kind.uses("wind")
            .at_start(Flag { lean: 0 })
            .inspect_with(|f| BTreeMap::from([("lean".into(), InspectValue::I64(f.lean))]))
            .on::<Gust>(|f, gust, _| {
                if gust.force < 0 {
                    return Err(SystemError::new(
                        "gust.negative",
                        "negative force",
                        "Pass a non-negative force.",
                    ));
                }
                f.lean += gust.force;
                Ok(())
            });
    });

    let mut runtime = linked.initialize()?;
    let descriptors = runtime.controls().describe();
    let addresses: Vec<&str> = descriptors.iter().map(|d| d.address.as_str()).collect();
    assert_eq!(addresses, vec!["cap:weather/gust", "wind/gust"]);
    assert_eq!(descriptors[0].params["force"], FieldType::I64);

    assert_eq!(runtime.tick(), Tick(0));
    runtime.enqueue(
        "cap:weather/gust",
        Tick(1),
        &ControlArgs::from([("force".into(), ControlValue::I64(7))]),
    )?;
    assert_eq!(runtime.controls().pending_count(), 1);

    runtime.step()?;
    assert_eq!(runtime.tick(), Tick(1));
    assert_eq!(runtime.controls().pending_count(), 0);

    let snapshots = runtime.inspect()?;
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].kind, "flag");
    assert_eq!(snapshots[0].values["lean"], InspectValue::I64(7));
    assert!(!runtime.is_failed());
    assert_eq!(runtime.entity_kinds(), vec!["flag".to_owned()]);
    assert_eq!(
        runtime.entity_from_bits(snapshots[0].id.to_bits()),
        Some(snapshots[0].id)
    );

    runtime.enqueue(
        "cap:weather/gust",
        Tick(2),
        &ControlArgs::from([("force".into(), ControlValue::I64(-1))]),
    )?;
    let stopped = runtime.step().err();
    assert_eq!(stopped.map(|e| e.code), Some("runtime.entity_failed"));
    assert!(runtime.is_failed());
    Ok(())
}
