use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use eng_core::{Phase, Slot};
use serde::{Deserialize, Deserializer, de};

use crate::{ManifestError, parse, unsigned_decimal};

/// An exact brick contract version, independent of its Cargo package version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        let mut parts = value.split('.');
        let mut next = || {
            parts
                .next()
                .filter(|part| unsigned_decimal(part))
                .and_then(|part| part.parse().ok())
        };
        if let (Some(major), Some(minor), Some(patch), None) =
            (next(), next(), next(), parts.next())
        {
            Ok(Self {
                major,
                minor,
                patch,
            })
        } else {
            Err(de::Error::custom(format!(
                "{value:?} is not an exact MAJOR.MINOR.PATCH version with unsigned decimal parts"
            )))
        }
    }
}

/// One of a brick's own entries, written `brick/name`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContractRef {
    pub brick: String,
    pub name: String,
}

impl<'de> Deserialize<'de> for ContractRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.split_once('/') {
            Some((brick, name)) if kebab(brick) && !name.is_empty() && !name.contains('/') => {
                Ok(Self {
                    brick: brick.into(),
                    name: name.into(),
                })
            }
            _ => Err(de::Error::custom(format!(
                "{value:?} must be a brick/name reference"
            ))),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capability {
    pub events: Vec<String>,
    pub controls: Vec<String>,
}

/// What a field of an event or a control can hold.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Bool,
    I64,
    U64,
    F32,
    String,
    /// The entity an event is about.
    Entity,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Schema {
    pub fields: BTreeMap<String, FieldType>,
}

#[derive(Debug, Deserialize)]
#[serde(remote = "Slot", rename_all = "lowercase")]
enum SlotDef {
    Startup,
    Prepare,
    Simulate,
    React,
    Draw,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct System {
    #[serde(with = "SlotDef")]
    pub phase: Slot,
    #[serde(default)]
    pub receives: Vec<ContractRef>,
    #[serde(default)]
    pub sends: Vec<ContractRef>,
    #[serde(default)]
    pub after: Vec<String>,
}

/// A host write control: it validates typed parameters and queues the brick's
/// declared event for its assigned tick. A brick holds nothing to read, so
/// there are no read controls.
#[derive(Debug)]
pub struct Control {
    pub event: String,
    pub params: BTreeMap<String, FieldType>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "effect", rename_all = "lowercase", deny_unknown_fields)]
enum ControlData {
    /// Kept only so validation can reject it, whatever else it says: a brick
    /// holds nothing to read.
    Read,
    Write {
        event: String,
        #[serde(default)]
        params: BTreeMap<String, FieldType>,
    },
}

/// Development maturity recorded in a brick's `brick.toml` (`D057`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, serde::Serialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum BrickStatus {
    Planned,
    LldWritten,
    InProgress,
    #[default]
    Implemented,
}

impl BrickStatus {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::LldWritten => "lld-written",
            Self::InProgress => "in-progress",
            Self::Implemented => "implemented",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BrickData {
    name: String,
    version: Version,
    #[serde(default)]
    status: BrickStatus,
    #[serde(default)]
    provides: Vec<String>,
    #[serde(default)]
    capabilities: BTreeMap<String, Capability>,
    /// Kept only so validation can reject it: a brick holds no values.
    #[serde(default)]
    config: Option<toml::Value>,
    #[serde(default)]
    events: BTreeMap<String, Schema>,
    #[serde(default)]
    systems: BTreeMap<String, System>,
    #[serde(default)]
    controls: BTreeMap<String, ControlData>,
}

/// A parsed brick contract. It names nothing outside the brick: no other brick,
/// and no entity or its values. The game connects bricks and entities.
#[derive(Debug)]
pub struct BrickManifest {
    file: String,
    name: String,
    version: Version,
    status: BrickStatus,
    provides: Vec<String>,
    capabilities: BTreeMap<String, Capability>,
    events: BTreeMap<String, Schema>,
    systems: BTreeMap<String, System>,
    controls: BTreeMap<String, Control>,
}

impl BrickManifest {
    /// Parses and validates a brick manifest, using `file` in diagnostics.
    pub fn parse(file: &str, source: &str) -> Result<Self, ManifestError> {
        let data: BrickData = parse(file, source)?;
        data.validate(file)?;
        let mut controls = BTreeMap::new();
        for (name, control) in data.controls {
            match control {
                ControlData::Read => {
                    return Err(ManifestError::manifest(
                        file,
                        format!("controls.{name} declares effect 'read'"),
                        "A brick holds nothing to read. Remove the control, or declare a write that sends an event.",
                    ));
                }
                ControlData::Write { event, params } => {
                    if !data
                        .events
                        .get(&event)
                        .is_some_and(|schema| schema.fields == params)
                    {
                        return Err(ManifestError::manifest(
                            file,
                            format!(
                                "controls.{name} must name a declared event {event:?} with exactly the same fields as params"
                            ),
                            "Set event and params to match an event declared in [events].",
                        ));
                    }
                    controls.insert(name, Control { event, params });
                }
            }
        }
        Ok(Self {
            file: file.into(),
            name: data.name,
            version: data.version,
            status: data.status,
            provides: data.provides,
            capabilities: data.capabilities,
            events: data.events,
            systems: data.systems,
            controls,
        })
    }

    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn status(&self) -> BrickStatus {
        self.status
    }

    pub fn provides(&self) -> &[String] {
        &self.provides
    }

    pub fn capabilities(&self) -> &BTreeMap<String, Capability> {
        &self.capabilities
    }

    pub fn events(&self) -> &BTreeMap<String, Schema> {
        &self.events
    }

    pub fn systems(&self) -> &BTreeMap<String, System> {
        &self.systems
    }

    pub fn controls(&self) -> &BTreeMap<String, Control> {
        &self.controls
    }
}

impl BrickData {
    fn validate(&self, file: &str) -> Result<(), ManifestError> {
        let names = Names(file);
        names.kebab("name", &self.name)?;
        names.kebab_list("provides", &self.provides)?;
        if let Some(config) = &self.config {
            let what = match config.as_table().and_then(|table| table.keys().next()) {
                Some(key) => format!("config.{key} declares a setting"),
                None => "config declares settings".into(),
            };
            return Err(ManifestError::manifest(
                file,
                what,
                "A brick holds no values. Put the setting in an entity of the game; the brick asks for it with an event.",
            ));
        }
        for (name, schema) in &self.events {
            names.nonempty("events", name)?;
            names.fields(&format!("events.{name}.fields"), &schema.fields)?;
        }
        for (name, control) in &self.controls {
            names.kebab("controls", name)?;
            if let ControlData::Write { params, .. } = control {
                names.fields(&format!("controls.{name}.params"), params)?;
            }
        }
        for (name, capability) in &self.capabilities {
            names.kebab("capabilities", name)?;
            if !self.provides.contains(name) {
                return Err(ManifestError::manifest(
                    file,
                    format!("capabilities.{name} is not in provides"),
                    "List the capability in provides before declaring its exports.",
                ));
            }
            validate_exports(file, name, "events", &capability.events, &self.events)?;
            validate_exports(file, name, "controls", &capability.controls, &self.controls)?;
        }
        for (name, system) in &self.systems {
            names.kebab("systems", name)?;
            let path = format!("systems.{name}");
            names.kebab_list(&format!("{path}.after"), &system.after)?;
            for (key, refs) in [("receives", &system.receives), ("sends", &system.sends)] {
                self.validate_refs(file, &format!("{path}.{key}"), refs, "event", &self.events)?;
            }
            if system.phase == Slot::Draw && !system.sends.is_empty() {
                return Err(ManifestError::manifest(
                    file,
                    format!("{path}.sends declares mutation in a draw system"),
                    "Use read-only access in draw or move the system to a tick phase.",
                ));
            }
            // What a control sends arrives in a tick, and draw reads what a tick sent.
            let unseen = self.controls.iter().find(|(_, control)| {
                matches!(control, ControlData::Write { event, .. }
                    if system.receives.iter().any(|read| read.name == *event))
            });
            if let (Slot::Draw, Some((control, _))) = (system.phase, unseen) {
                return Err(ManifestError::manifest(
                    file,
                    format!(
                        "controls.{control} sends an event that {path} reads in draw, which never sees it"
                    ),
                    "Send it to an entity, which keeps the value and asks to be drawn on every tick.",
                ));
            }
        }
        Ok(())
    }

    fn validate_refs<T>(
        &self,
        file: &str,
        key: &str,
        refs: &[ContractRef],
        kind: &str,
        declarations: &BTreeMap<String, T>,
    ) -> Result<(), ManifestError> {
        Names(file).unique(key, refs)?;
        for ContractRef { brick, name } in refs {
            if brick != &self.name {
                return Err(ManifestError::manifest(
                    file,
                    format!("{key} names another brick: {brick}/{name}"),
                    "A brick names only its own entries. Connect bricks in the game instead.",
                ));
            }
            if !declarations.contains_key(name) {
                return Err(ManifestError::manifest(
                    file,
                    format!("{key} references undeclared local {kind} {brick}/{name}"),
                    "Reference an entry declared by this brick or declare the missing entry.",
                ));
            }
        }
        Ok(())
    }
}

fn validate_exports<T>(
    file: &str,
    capability: &str,
    kind: &str,
    exports: &[String],
    declarations: &BTreeMap<String, T>,
) -> Result<(), ManifestError> {
    let key = format!("capabilities.{capability}.{kind}");
    Names(file).unique(&key, exports)?;
    for export in exports {
        if !declarations.contains_key(export) {
            return Err(ManifestError::manifest(
                file,
                format!("{key} exports undeclared entry {export:?}"),
                "Export only entries declared by this brick.",
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(remote = "Phase", rename_all = "lowercase")]
enum PhaseDef {
    Prepare,
    Simulate,
    React,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct TickPhase(#[serde(with = "PhaseDef")] Phase);

fn phase_override<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Phase>, D::Error> {
    Option::<TickPhase>::deserialize(deserializer).map(|phase| phase.map(|phase| phase.0))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemOverride {
    #[serde(default, deserialize_with = "phase_override")]
    pub phase: Option<Phase>,
    pub after: Option<Vec<String>>,
    pub after_bricks: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameBrick {
    pub version: Version,
    /// Kept only so validation can reject it: a brick holds no values.
    #[serde(default)]
    config: Option<toml::Value>,
    #[serde(default)]
    pub systems: BTreeMap<String, SystemOverride>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GameData {
    #[serde(default)]
    bricks: BTreeMap<String, GameBrick>,
    #[serde(default)]
    start_scene: Option<String>,
}

#[derive(Debug)]
pub struct GameManifest {
    bricks: BTreeMap<String, GameBrick>,
    file: String,
    start_scene: Option<String>,
}

impl GameManifest {
    /// Parses an explicit game selection.
    pub fn parse(file: &str, source: &str) -> Result<Self, ManifestError> {
        let game: GameData = parse(file, source)?;
        let names = Names(file);
        for (name, brick) in &game.bricks {
            names.kebab("bricks", name)?;
            if brick.config.is_some() {
                return Err(ManifestError::manifest(
                    file,
                    format!("bricks.{name}.config declares settings"),
                    "A brick holds no values. Put the setting in an entity of the game; the brick asks for it with an event.",
                ));
            }
            for (system, overrides) in &brick.systems {
                names.kebab(&format!("bricks.{name}.systems"), system)?;
                let path = format!("bricks.{name}.systems.{system}");
                if let Some(after) = &overrides.after {
                    names.kebab_list(&format!("{path}.after"), after)?;
                }
                if let Some(after_bricks) = &overrides.after_bricks {
                    names.kebab_list(&format!("{path}.after_bricks"), after_bricks)?;
                }
            }
        }
        Ok(Self {
            bricks: game.bricks,
            file: file.into(),
            start_scene: game.start_scene,
        })
    }

    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    pub fn bricks(&self) -> &BTreeMap<String, GameBrick> {
        &self.bricks
    }

    /// The scene the game loads at startup, exactly as written in game.toml,
    /// or `None` when the game declares none. eng-scene normalizes and
    /// validates the path when the scene loads.
    pub fn start_scene(&self) -> Option<&str> {
        self.start_scene.as_deref()
    }
}

fn kebab(value: &str) -> bool {
    value.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

struct Names<'a>(&'a str);

impl Names<'_> {
    fn unique<T: Ord + fmt::Debug>(&self, key: &str, values: &[T]) -> Result<(), ManifestError> {
        let mut seen = BTreeSet::new();
        for value in values {
            if !seen.insert(value) {
                return Err(ManifestError::manifest(
                    self.0,
                    format!("{key} contains duplicate entry {value:?}"),
                    "List each entry only once.",
                ));
            }
        }
        Ok(())
    }

    fn kebab_list(&self, key: &str, values: &[String]) -> Result<(), ManifestError> {
        self.kebabs(key, values)?;
        self.unique(key, values)
    }

    fn kebab(&self, key: &str, value: &str) -> Result<(), ManifestError> {
        if kebab(value) {
            Ok(())
        } else {
            Err(ManifestError::manifest(
                self.0,
                format!("{key} has invalid name {value:?}"),
                "Use lowercase kebab-case.",
            ))
        }
    }

    fn kebabs(
        &self,
        key: &str,
        values: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<(), ManifestError> {
        for value in values {
            self.kebab(key, value.as_ref())?;
        }
        Ok(())
    }

    fn nonempty(&self, key: &str, value: &str) -> Result<(), ManifestError> {
        if value.is_empty() {
            Err(ManifestError::manifest(
                self.0,
                format!("{key} has an empty name"),
                "Use a non-empty, case-sensitive name.",
            ))
        } else {
            Ok(())
        }
    }

    fn fields(
        &self,
        path: &str,
        fields: &BTreeMap<String, FieldType>,
    ) -> Result<(), ManifestError> {
        fields.keys().try_for_each(|name| self.nonempty(path, name))
    }
}
