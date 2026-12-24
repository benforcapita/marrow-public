use eng_brick::{
    BrickManifest, Config, ConfigValue, ContractRef, Control, FieldType, GameManifest,
};
use eng_core::{Phase, Slot};

type Test = Result<(), Box<dyn std::error::Error>>;
const BRICK: &str = include_str!("fixtures/brick.toml");
const GAME: &str = include_str!("fixtures/game.toml");
const MINIMAL: &str = "name = 'test-switch'\nversion = '1.2.3'\n";

#[test]
fn parses_full_brick_contract_and_game_overrides() -> Test {
    let brick = BrickManifest::parse("brick.toml", BRICK)?;
    assert_eq!(brick.name(), "test-switch");
    assert_eq!(brick.version().to_string(), "1.2.3");
    assert_eq!(brick.provides(), ["switch"]);
    assert_eq!(
        brick.capabilities()["switch"].controls,
        ["enabled", "set-enabled"]
    );
    assert_eq!(brick.events()["Changed"].fields.len(), 2);
    assert_eq!(brick.events()["Changed"].fields["enabled"], FieldType::Bool);
    assert!(matches!(&brick.controls()["enabled"],
        Control::Read { config, returns: FieldType::Bool } if config == "enabled"
    ));
    assert!(matches!(&brick.controls()["set-enabled"],
        Control::Write { event, params } if event == "Changed" && params["enabled"] == FieldType::Bool
    ));
    assert_eq!(
        brick.config().len(),
        4,
        "every declared config field is kept"
    );
    assert_eq!(brick.config()["enabled"].default, ConfigValue::Bool(false));
    assert_eq!(brick.config()["limit"].default, ConfigValue::U64(u64::MAX));
    assert_eq!(brick.config()["offset"].default, ConfigValue::I64(i64::MIN));
    assert_eq!(
        brick.config()["label"].default,
        ConfigValue::String("initial".into())
    );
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
    assert!(brick.config().is_empty());
    for source in ["", "[bricks]", "bricks = {}"] {
        let game = GameManifest::parse("game.toml", source)?;
        assert!(game.bricks().is_empty());
        assert!(brick.merge_config(&game, &Config::new())?.is_empty());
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
        "[config.enabled]\ntype = 'bool'\ndefault = false\nother = true",
        "[events.Changed]\nother = true",
        "[systems.update]\nphase = 'prepare'\nother = true",
        "[controls.enabled]\neffect = 'read'\nreturns = 'bool'\nother = true",
        "[capabilities.switch]\nother = true",
    ] {
        assert!(
            BrickManifest::parse("brick.toml", &format!("{MINIMAL}{addition}")).is_err(),
            "{addition}"
        );
    }
    for source in [
        "other = true",
        "[bricks.test-switch]\nversion = '1.2.3'\nother = true",
        "[bricks.test-switch]\nversion = '1.2.3'\n[bricks.test-switch.systems.update]\nother = true",
        "[bricks.test-switch]\nversion = '1.2.3'\n[bricks.test-switch]\nversion = '2.0.0'",
    ] {
        assert!(
            GameManifest::parse("game.toml", source).is_err(),
            "{source}"
        );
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
        assert!(
            BrickManifest::parse(
                "brick.toml",
                &format!("name = 'test-switch'\nversion = '{version}'")
            )
            .is_err()
        );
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
        ("[controls.enabled]", "[controls.Enabled]", "controls"),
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
            "controls = [\"enabled\", \"set-enabled\"]",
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
        assert!(
            GameManifest::parse("game.toml", &GAME.replace(from, to)).is_err(),
            "{to}"
        );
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
fn controls_must_match_local_events_or_config_and_cannot_be_called_by_bricks() -> Test {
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
            BRICK.replace("config = \"enabled\"", "config = 'missing'"),
            "controls.enabled",
        ),
        (
            BRICK.replace("returns = \"bool\"", "returns = 'i64'"),
            "controls.enabled",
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

#[test]
fn event_and_control_fields_use_a_fixed_list_of_types() -> Test {
    for kind in ["bool", "i64", "u64", "f32", "string", "entity"] {
        let source = format!("{MINIMAL}[events.Changed.fields]\nvalue = '{kind}'");
        BrickManifest::parse("brick.toml", &source)?;
    }
    for addition in [
        "[events.Changed.fields]\nvalue = 'banana'",
        "[events.Changed.fields]\nvalue = 'Bool'",
        "[controls.get]\neffect = 'read'\nconfig = 'enabled'\nreturns = 'banana'",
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
            "controls = [\"enabled\", \"set-enabled\"]",
            "enabled",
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
fn merges_defaults_game_and_launch_per_field() -> Test {
    let brick = BrickManifest::parse("brick.toml", BRICK)?;
    let empty = GameManifest::parse("game.toml", "")?;
    let defaults = brick.merge_config(&empty, &Config::new())?;
    assert_eq!(defaults["enabled"], ConfigValue::Bool(false));
    assert_eq!(defaults["limit"], ConfigValue::U64(u64::MAX));
    assert_eq!(defaults["offset"], ConfigValue::I64(i64::MIN));
    let game = GameManifest::parse("game.toml", GAME)?;
    let game_values = brick.merge_config(&game, &Config::new())?;
    assert_eq!(game_values["enabled"], ConfigValue::Bool(true));
    assert_eq!(game_values["limit"], ConfigValue::U64(0));
    let launch = Config::from([
        ("enabled".into(), ConfigValue::Bool(false)),
        ("limit".into(), ConfigValue::U64(u64::MAX)),
    ]);
    let merged = brick.merge_config(&game, &launch)?;
    assert_eq!(merged["enabled"], ConfigValue::Bool(false));
    assert_eq!(merged["limit"], ConfigValue::U64(u64::MAX));
    assert_eq!(merged["label"], ConfigValue::String("initial".into()));
    Ok(())
}

#[test]
fn rejects_bad_config_defaults_and_overrides_without_coercion() -> Test {
    let brick = BrickManifest::parse("brick.toml", BRICK)?;
    let launch = Config::from([("limit".into(), ConfigValue::U64(0))]);
    for invalid in [
        "'18446744073709551616'",
        "'-1'",
        "'+1'",
        "' 1'",
        "''",
        "1",
        "1.0",
    ] {
        let source = BRICK.replace("\"18446744073709551615\"", invalid);
        let error = BrickManifest::parse("fixtures/brick.toml", &source)
            .err()
            .ok_or("accepted an invalid default")?;
        assert_eq!(error.code, "brick.invalid_config");
        assert_eq!(error.file.as_deref(), Some("fixtures/brick.toml"));
        assert!(error.message.contains("config.limit.default"));

        let source = GAME.replace("\"0\"", invalid);
        let game = GameManifest::parse("fixtures/game.toml", &source)?;
        let error = brick
            .merge_config(&game, &launch)
            .err()
            .ok_or("accepted an invalid game override")?;
        assert_eq!(error.code, "brick.invalid_config");
        assert_eq!(error.file.as_deref(), Some("fixtures/game.toml"));
        assert!(error.message.contains("bricks.test-switch.config.limit"));
    }
    for overrides in [
        "extra = true",
        "enabled = 'true'",
        "label = 1",
        "offset = 1.5",
        "offset = '1'",
    ] {
        let game = GameManifest::parse(
            "game.toml",
            &format!(
                "[bricks.test-switch]\nversion = '1.2.3'\n[bricks.test-switch.config]\n{overrides}"
            ),
        )?;
        let error = brick
            .merge_config(&game, &Config::new())
            .err()
            .ok_or("accepted bad game config")?;
        assert_eq!(error.code, "brick.invalid_config");
    }
    let game = GameManifest::parse("game.toml", GAME)?;
    for (key, value) in [
        ("extra", ConfigValue::Bool(true)),
        ("limit", ConfigValue::I64(0)),
        ("limit", ConfigValue::String("0".into())),
    ] {
        let error = brick
            .merge_config(&game, &Config::from([(key.into(), value)]))
            .err()
            .ok_or("accepted bad launch config")?;
        assert_eq!(error.code, "brick.invalid_config");
        assert!(error.message.contains(&format!("launch config.{key}")));
    }
    Ok(())
}
