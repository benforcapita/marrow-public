use eng_brick::{BrickManifest, BrickStatus, ContractRef, FieldType, GameManifest};
use eng_core::{Phase, Slot};

type Test = Result<(), Box<dyn std::error::Error>>;
const BRICK: &str = include_str!("fixtures/brick.toml");
const GAME: &str = include_str!("fixtures/game.toml");
const MINIMAL: &str = "name = 'test-switch'\nversion = '1.2.3'\n";
const INVALID: &str = "brick.invalid_manifest";

#[test]
fn parses_full_brick_contract_and_game_overrides() -> Test {
    let brick = BrickManifest::parse("brick.toml", BRICK)?;
    assert_eq!(brick.name(), "test-switch");
    assert_eq!(brick.version().to_string(), "1.2.3");
    assert_eq!(brick.provides(), ["switch"]);
    assert_eq!(brick.capabilities()["switch"].controls, ["set-enabled"]);
    assert_eq!(brick.events()["Changed"].fields.len(), 2);
    assert_eq!(brick.events()["Changed"].fields["enabled"], FieldType::Bool);
    let control = &brick.controls()["set-enabled"];
    assert_eq!(control.event, "Changed");
    assert_eq!(control.params["enabled"], FieldType::Bool);
    assert_eq!(brick.systems()["initialize"].phase, Slot::Startup);
    assert_eq!(brick.systems()["collect"].phase, Slot::Prepare);
    assert_eq!(brick.systems()["observe"].phase, Slot::React);
    assert_eq!(brick.systems()["present"].phase, Slot::Draw);
    let system = &brick.systems()["update"];
    assert_eq!(system.phase, Slot::Simulate);
    let changed = [ContractRef {
        brick: "test-switch".into(),
        name: "Changed".into(),
    }];
    assert_eq!(system.receives, changed);
    assert_eq!(system.sends, changed);
    assert_eq!(system.after, ["collect"]);

    let game = GameManifest::parse("game.toml", GAME)?;
    let selection = &game.bricks()["test-switch"];
    assert_eq!(selection.version, brick.version());
    assert_eq!(selection.systems["update"].phase, Some(Phase::React));
    assert_eq!(selection.systems["update"].after, Some(vec![]));
    assert_eq!(selection.systems["update"].after_bricks, None);
    assert_eq!(selection.systems["observe"].phase, None);
    assert_eq!(selection.systems["observe"].after, None);
    assert_eq!(selection.systems["observe"].after_bricks, Some(vec![]));
    Ok(())
}

#[test]
fn accepts_minimal_brick_and_empty_selection() -> Test {
    let brick = BrickManifest::parse("brick.toml", MINIMAL)?;
    assert!(brick.systems().is_empty());
    for source in ["", "[bricks]", "bricks = {}"] {
        let game = GameManifest::parse("game.toml", source)?;
        assert!(game.bricks().is_empty());
        assert_eq!(game.start_scene(), None);
    }
    Ok(())
}

#[test]
fn parses_optional_start_scene_and_rejects_non_string_values() -> Test {
    let game = GameManifest::parse(
        "game.toml",
        "start_scene = 'scenes/arena.scene.json'\n[bricks]\n",
    )?;
    assert_eq!(game.start_scene(), Some("scenes/arena.scene.json"));
    for source in [
        "start_scene = 1",
        "start_scene = ['a']",
        "start_scene = true",
    ] {
        let error = GameManifest::parse("game.toml", source)
            .err()
            .ok_or("accepted a non-string start_scene")?;
        assert_eq!(error.code, "brick.invalid_manifest", "{source}");
    }
    Ok(())
}

#[test]
fn rejects_unknown_keys_and_duplicates_with_source_locations() -> Test {
    let error = BrickManifest::parse("fixtures/brick.toml", &format!("{MINIMAL}surprise = true"))
        .err()
        .ok_or("accepted unknown key")?;
    assert_eq!(error.code, "brick.invalid_manifest");
    assert_eq!(error.file.as_deref(), Some("fixtures/brick.toml"));
    assert_eq!(error.line, Some(3));
    assert!(error.message.contains("surprise"));
    assert!(!error.hint.is_empty());
    for addition in [
        "name = 'test-other'",
        "[requires]\nother = []",
        "[events.Changed]\nother = true",
        "[systems.update]\nphase = 'prepare'\nother = true",
        "[controls.enabled]\neffect = 'read'\nreturns = 'bool'\nother = true",
        "[capabilities.switch]\nother = true",
    ] {
        let error = BrickManifest::parse("brick.toml", &format!("{MINIMAL}{addition}")).err();
        assert_eq!(error.map(|e| e.code), Some(INVALID), "{addition}");
    }
    for source in [
        "other = true",
        "[bricks.test-switch]\nversion = '1.2.3'\nother = true",
        "[bricks.test-switch]\nversion = '1.2.3'\n[bricks.test-switch.systems.update]\nother = true",
        "[bricks.test-switch]\nversion = '1.2.3'\n[bricks.test-switch]\nversion = '2.0.0'",
    ] {
        let error = GameManifest::parse("game.toml", source).err();
        assert_eq!(error.map(|e| e.code), Some(INVALID), "{source}");
    }
    Ok(())
}

#[test]
fn rejects_non_exact_versions_in_identity_and_selection() -> Test {
    for version in [
        "latest",
        "^1.2.3",
        "1.2",
        "1.2.3.4",
        "1..3",
        "+1.2.3",
        "1.2.-3",
        " 1.2.3",
        "18446744073709551616.0.0",
    ] {
        let error = BrickManifest::parse(
            "brick.toml",
            &format!("name = 'test-switch'\nversion = '{version}'"),
        )
        .err();
        assert_eq!(error.map(|e| e.code), Some(INVALID), "{version}");
        let error = GameManifest::parse(
            "game.toml",
            &format!("[bricks.test-switch]\nversion = '{version}'"),
        )
        .err()
        .ok_or("accepted an invalid game version")?;
        assert!(
            error.message.contains("bricks.test-switch.version"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
fn validates_names_references_exports_and_read_only_declarations() -> Test {
    for (from, to, diagnostic) in [
        ("name = \"test-switch\"", "name = 'Test-Switch'", "name"),
        (
            "provides = [\"switch\"]",
            "provides = ['switch-']",
            "provides",
        ),
        ("[systems.update]", "[systems.up--date]", "systems"),
        (
            "[controls.set-enabled]",
            "[controls.Set-enabled]",
            "controls",
        ),
        ("[events.Changed.fields]", "[events.\"\".fields]", "events"),
        (
            "Enabled = \"bool\"",
            "\"\" = 'bool'",
            "events.Changed.fields",
        ),
        (
            "provides = [\"switch\"]",
            "provides = []",
            "capabilities.switch",
        ),
        (
            "events = [\"Changed\"]",
            "events = ['changed']",
            "capabilities.switch.events",
        ),
        (
            "controls = [\"set-enabled\"]",
            "controls = ['missing']",
            "capabilities.switch.controls",
        ),
        ("test-switch/Changed", "Switch/Changed", "brick/name"),
        ("test-switch/Changed", "test-switch/", "brick/name"),
        ("test-switch/Changed", "test-switch/x/Changed", "brick/name"),
        (
            "after = [\"collect\"]",
            "after = ['Collect']",
            "systems.update.after",
        ),
        (
            "phase = \"simulate\"",
            "phase = 'draw'",
            "systems.update.sends",
        ),
        (
            "phase = \"draw\"",
            "phase = 'draw'\nsends = ['test-switch/Changed']",
            "systems.present.sends",
        ),
    ] {
        assert!(BRICK.contains(from), "missing fixture input: {from}");
        let error = BrickManifest::parse("brick.toml", &BRICK.replace(from, to))
            .err()
            .ok_or_else(|| format!("accepted {to}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains(diagnostic), "{error}");
    }
    for (from, to) in [
        ("bricks.test-switch", "bricks.Test-Switch"),
        ("systems.update", "systems.Update"),
        ("phase = \"react\"", "phase = 'startup'"),
        ("phase = \"react\"", "phase = 'draw'"),
        ("after = []", "after = ['Update']"),
        ("after_bricks = []", "after_bricks = ['test_target']"),
        ("after = []", "after = ['collect', 'collect']"),
        ("after_bricks = []", "after_bricks = ['test-a', 'test-a']"),
    ] {
        assert!(GAME.contains(from), "missing fixture input: {from}");
        let error = GameManifest::parse("game.toml", &GAME.replace(from, to)).err();
        assert_eq!(error.map(|e| e.code), Some(INVALID), "{to}");
    }
    Ok(())
}

#[test]
fn a_brick_names_only_its_own_declared_entries() -> Test {
    let system = "phase = 'simulate'";
    for (key, missing) in [("receives", "State"), ("sends", "changed")] {
        let section = "systems.update";
        let source = format!(
            "{MINIMAL}[events.Changed]\n\
            [{section}]\n{system}\n{key} = ['test-switch/{missing}']",
        );
        let error = BrickManifest::parse("brick.toml", &source)
            .err()
            .ok_or("accepted an undeclared local reference")?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(
            error.message.contains(&format!("{section}.{key}")),
            "{error}"
        );
        assert!(
            error.message.contains(&format!("test-switch/{missing}")),
            "{error}"
        );
        let source = source.replace("test-switch/", "test-other/");
        let error = BrickManifest::parse("brick.toml", &source)
            .err()
            .ok_or("accepted another brick's entry")?;
        assert!(error.message.contains("names another brick"), "{error}");
    }
    for dependency in [
        "[requires.bricks]\ntest-other = '1.0.0'",
        "[requires]\ncapabilities = ['source']",
        "[systems.update]\nphase = 'simulate'\nafter_bricks = ['test-other']",
        "[systems.update]\nphase = 'simulate'\nreceives = ['cap:source/Changed']",
    ] {
        let error = BrickManifest::parse("brick.toml", &format!("{MINIMAL}{dependency}"))
            .err()
            .ok_or_else(|| format!("accepted a dependency: {dependency}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
    }
    Ok(())
}

#[test]
fn controls_must_match_local_events_and_cannot_be_called_by_bricks() -> Test {
    for (source, key) in [
        (
            BRICK.replace("event = \"Changed\"", "event = 'test-other/Changed'"),
            "controls.set-enabled",
        ),
        (
            BRICK.replace("event = \"Changed\"", "event = 'Missing'"),
            "controls.set-enabled",
        ),
        (
            BRICK.replace(
                "[controls.set-enabled.params]\nEnabled = \"bool\"\nenabled = \"bool\"",
                "[controls.set-enabled.params]\nenabled = 'bool'",
            ),
            "controls.set-enabled",
        ),
        (
            BRICK.replace(
                "[controls.set-enabled.params]\nEnabled = \"bool\"",
                "[controls.set-enabled.params]\nEnabled = 'i64'",
            ),
            "controls.set-enabled",
        ),
        (
            BRICK.replace(
                "phase = \"simulate\"",
                "phase = 'simulate'\ncalls = ['test-switch/enabled']",
            ),
            "calls",
        ),
        (
            BRICK.replace("phase = \"draw\"", "phase = 'draw'\ncalls = []"),
            "calls",
        ),
    ] {
        let error = BrickManifest::parse("brick.toml", &source)
            .err()
            .ok_or("accepted an invalid control contract")?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains(key), "{error}");
    }
    Ok(())
}

/// `draw` never sees what the host sends into a tick (D080).
#[test]
fn a_control_cannot_send_an_event_that_draw_reads() -> Test {
    let source = |phase: &str| {
        format!(
            "{MINIMAL}
            [events.Show]
            [controls.show]
            effect = 'write'
            event = 'Show'
            params = {{}}
            [systems.present]
            phase = '{phase}'
            receives = ['test-switch/Show']
            "
        )
    };
    let error = BrickManifest::parse("brick.toml", &source("draw"))
        .err()
        .ok_or("accepted a control that does nothing")?;
    assert_eq!(error.code, INVALID);
    for part in ["controls.show", "systems.present"] {
        assert!(error.message.contains(part), "{error}");
    }
    assert!(error.hint.contains("entity"), "{error}");
    for phase in ["prepare", "simulate", "react"] {
        BrickManifest::parse("brick.toml", &source(phase))?;
    }
    // An event that no control sends may be read in draw.
    let asked = source("draw").replace("event = 'Show'", "event = 'Set'") + "[events.Set]\n";
    BrickManifest::parse("brick.toml", &asked)?;
    Ok(())
}

#[test]
fn a_brick_cannot_declare_settings() -> Test {
    for source in [
        "[config.enabled]\ntype = 'bool'\ndefault = false",
        "[config]",
        "config = {}",
        "config = false",
    ] {
        let error = BrickManifest::parse("brick.toml", &format!("{MINIMAL}{source}"))
            .err()
            .ok_or_else(|| format!("accepted brick settings: {source}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains("config"), "{error}");
        assert!(
            error.hint.contains("Put the setting in an entity"),
            "hint teaches the rule: {error}"
        );
    }
    for source in [
        "[bricks.test-switch]\nversion = '1.2.3'\n[bricks.test-switch.config]\nenabled = true",
        "[bricks.test-switch]\nversion = '1.2.3'\n[bricks.test-switch.config]",
        "[bricks.test-switch]\nversion = '1.2.3'\nconfig = { enabled = true }",
        "[bricks.test-switch]\nversion = '1.2.3'\nconfig = {}",
        "[bricks.test-switch]\nversion = '1.2.3'\nconfig = 'none'",
    ] {
        let error = GameManifest::parse("game.toml", source)
            .err()
            .ok_or_else(|| format!("accepted game settings: {source}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains("config"), "{error}");
        assert!(
            error.hint.contains("Put the setting in an entity"),
            "hint teaches the rule: {error}"
        );
    }
    Ok(())
}

#[test]
fn a_read_control_is_rejected() -> Test {
    for control in [
        "effect = 'read'\nconfig = 'enabled'\nreturns = 'bool'",
        "effect = 'read'\nconfig = 'enabled'",
        "effect = 'read'",
        "effect = 'read'\nreturns = 'banana'",
        "effect = 'read'\nparams = {}\nevent = 'Changed'",
    ] {
        let source = format!("{MINIMAL}[controls.enabled]\n{control}");
        let error = BrickManifest::parse("brick.toml", &source)
            .err()
            .ok_or_else(|| format!("accepted a read control: {control}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains("controls.enabled"), "{error}");
        assert!(
            error.hint.contains("nothing to read"),
            "hint teaches the rule: {error}"
        );
    }
    Ok(())
}

#[test]
fn event_and_control_fields_use_a_fixed_list_of_types() -> Test {
    for kind in ["bool", "i64", "u64", "f32", "string", "entity"] {
        let source = format!("{MINIMAL}[events.Changed.fields]\nvalue = '{kind}'");
        BrickManifest::parse("brick.toml", &source)?;
    }
    for addition in [
        "[events.Changed.fields]\nvalue = 'banana'",
        "[events.Changed.fields]\nvalue = 'Bool'",
        "[controls.set]\neffect = 'write'\nevent = 'Changed'\nparams = { value = 'banana' }",
    ] {
        let error = BrickManifest::parse("brick.toml", &format!("{MINIMAL}{addition}"))
            .err()
            .ok_or_else(|| format!("accepted {addition}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains("expected one of"), "{error}");
        assert!(error.line.is_some_and(|line| line >= 3), "{error}");
    }
    Ok(())
}

#[test]
fn a_brick_cannot_declare_or_touch_an_entitys_values() -> Test {
    for (addition, key) in [
        ("[components.State.fields]\nhealth = 'i64'", "components"),
        ("[systems.update]\nphase = 'simulate'\nreads = []", "reads"),
        (
            "[systems.update]\nphase = 'simulate'\nwrites = []",
            "writes",
        ),
        (
            "[controls.heal]\neffect = 'write'\nevent = 'Changed'\nwrites = []",
            "writes",
        ),
        (
            "provides = ['life']\n[capabilities.life]\ncomponents = []",
            "components",
        ),
    ] {
        let error = BrickManifest::parse("brick.toml", &format!("{MINIMAL}{addition}"))
            .err()
            .ok_or_else(|| format!("accepted {addition}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains(&format!("`{key}`")), "{error}");
    }
    Ok(())
}

#[test]
fn rejects_duplicate_brick_declaration_list_entries() -> Test {
    for (from, repeated, path) in [
        ("provides = [\"switch\"]", "switch", "provides"),
        (
            "events = [\"Changed\"]",
            "Changed",
            "capabilities.switch.events",
        ),
        (
            "controls = [\"set-enabled\"]",
            "set-enabled",
            "capabilities.switch.controls",
        ),
        ("after = [\"collect\"]", "collect", "systems.update.after"),
        (
            "receives = [\"test-switch/Changed\"]",
            "test-switch/Changed",
            "systems.update.receives",
        ),
        (
            "sends = [\"test-switch/Changed\"]",
            "test-switch/Changed",
            "systems.update.sends",
        ),
    ] {
        assert!(BRICK.contains(from), "missing fixture input: {from}");
        let duplicate = from.replace(']', &format!(", '{repeated}']"));
        let error = BrickManifest::parse("brick.toml", &BRICK.replacen(from, &duplicate, 1))
            .err()
            .ok_or_else(|| format!("accepted duplicate: {duplicate}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert!(error.message.contains(path), "{error}");
        assert!(error.message.contains("duplicate entry"), "{error}");
    }
    Ok(())
}

#[test]
fn parses_and_validates_brick_status_metadata() -> Test {
    let default_brick = BrickManifest::parse("brick.toml", MINIMAL)?;
    assert_eq!(default_brick.status(), BrickStatus::Implemented);
    assert_eq!(default_brick.status().as_str(), "implemented");

    for (raw, expected) in [
        ("planned", BrickStatus::Planned),
        ("lld-written", BrickStatus::LldWritten),
        ("in-progress", BrickStatus::InProgress),
        ("implemented", BrickStatus::Implemented),
    ] {
        let source = format!("{MINIMAL}status = '{raw}'\n");
        let parsed = BrickManifest::parse("brick.toml", &source)?;
        assert_eq!(parsed.status(), expected);
        assert_eq!(parsed.status().as_str(), raw);
    }

    for invalid in ["lld_written", "in_progress", "wip", "Planned", ""] {
        let source = format!("{MINIMAL}status = '{invalid}'\n");
        let error = BrickManifest::parse("bricks/bad/brick.toml", &source)
            .err()
            .ok_or_else(|| format!("accepted invalid status {invalid:?}"))?;
        assert_eq!(error.code, "brick.invalid_manifest");
        assert_eq!(error.file.as_deref(), Some("bricks/bad/brick.toml"));
        assert_eq!(error.line, Some(3));
        assert!(!error.hint.is_empty());
    }
    Ok(())
}
