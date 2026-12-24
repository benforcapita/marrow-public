use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};

use eng_core::{Brick, Entity, Event, EventType, Phase, Registration, RuntimeBuilder, Slot};

use crate::control::{BoundControl, MakeEvent, PendingEvent};
use crate::{
    BrickManifest, Config, ConfigValue, Control, ControlArgs, ControlBus, ControlValue, FieldType,
    GameManifest, LinkedGame, ManifestError, resolve,
};

/// A Rust type that a `brick.toml` field type can describe.
pub trait Field: Sized {
    const TYPE: FieldType;

    #[doc(hidden)]
    fn from_control(value: &ControlValue) -> Option<Self>;
}

macro_rules! fields {
    ($(($rust:ty => $type:ident, $read:expr)),*) => {
        $(impl Field for $rust {
            const TYPE: FieldType = FieldType::$type;

            fn from_control(value: &ControlValue) -> Option<Self> {
                if let ControlValue::$type(value) = value {
                    Some($read(value))
                } else {
                    None
                }
            }
        })*
    };
}
fields!(
    (bool => Bool, |v: &bool| *v),
    (i64 => I64, |v: &i64| *v),
    (u64 => U64, |v: &u64| *v),
    (f32 => F32, |v: &f32| *v),
    (Entity => Entity, |v: &Entity| *v),
    (String => String, |v: &String| v.clone())
);

/// An event that a brick exports. Write it with [`publish!`](crate::publish).
pub trait Published: Event + Sized {
    const NAME: &'static str;
    const FIELDS: &'static [(&'static str, FieldType)];

    #[doc(hidden)]
    fn from_control(args: &ControlArgs) -> Option<Self>;
}

/// Exports an event under its Rust name. The macro defines the struct, so the
/// fields in the manifest can never drift from the Rust type. Every field must be
/// a plain value (`bool`, `i64`, `u64`, `f32`, `String` or `Entity`): nothing two
/// holders can change may ride in an event. With `for`, only the entity in that
/// field gets the event. Otherwise every subscriber does.
///
/// ```
/// use eng_brick::publish;
/// use eng_core::Entity;
/// publish!(Hit for enemy { enemy: Entity, damage: i64 });
/// publish!(Fly {});
/// ```
///
/// A field that is not a plain value does not compile:
///
/// ```compile_fail,E0277
/// use eng_brick::publish;
/// publish!(Note { text: Box<String> });
/// ```
///
/// ```compile_fail,E0277
/// use eng_brick::publish;
/// use std::sync::{Arc, Mutex};
/// publish!(Shared { lock: Arc<Mutex<u64>> });
/// ```
#[macro_export]
macro_rules! publish {
    ($(#[$meta:meta])* $event:ident $(for $target:ident)? { $($field:ident: $type:ty),* $(,)? }) => {
        $(#[$meta])*
        pub struct $event {
            $(pub $field: $type,)*
        }
        impl $crate::Sealed for $event {}
        impl $crate::Event for $event {
            const EXPORTED: bool = true;
            $(fn target(&self) -> Option<$crate::Entity> {
                Some(self.$target)
            })?
        }
        impl $crate::Published for $event {
            const NAME: &'static str = stringify!($event);
            const FIELDS: &'static [(&'static str, $crate::FieldType)] =
                &[$((stringify!($field), <$type as $crate::Field>::TYPE)),*];

            fn from_control(args: &$crate::ControlArgs) -> Option<Self> {
                let _ = args;
                Some(Self {
                    $($field: <$type as $crate::Field>::from_control(
                        args.get(stringify!($field).trim_start_matches("r#"))?,
                    )?),*
                })
            }
        }
        const _: () = {
            fn plain<T: $crate::Value>() {}
            $(let _ = plain::<$type>;)*
        };
    };
}

/// The config of one brick, merged from its defaults, the game and the launch.
pub struct Settings<'a> {
    file: &'a str,
    config: &'a Config,
}

impl Settings<'_> {
    fn get<T>(
        &self,
        name: &str,
        wanted: &str,
        read: impl Fn(&ConfigValue) -> Option<T>,
    ) -> Result<T, ManifestError> {
        self.config.get(name).and_then(read).ok_or_else(|| {
            ManifestError::contract(
                self.file,
                format!("the Rust brick reads config.{name} as {wanted}, which is not declared"),
                "Declare the field with that type, or read what is declared.",
            )
        })
    }

    pub fn bool(&self, name: &str) -> Result<bool, ManifestError> {
        self.get(name, "bool", |value| match value {
            ConfigValue::Bool(value) => Some(*value),
            _ => None,
        })
    }

    pub fn i64(&self, name: &str) -> Result<i64, ManifestError> {
        self.get(name, "i64", |value| match value {
            ConfigValue::I64(value) => Some(*value),
            _ => None,
        })
    }

    pub fn u64(&self, name: &str) -> Result<u64, ManifestError> {
        self.get(name, "u64", |value| match value {
            ConfigValue::U64(value) => Some(*value),
            _ => None,
        })
    }

    /// Text for as long as the program runs, because a system can hold only `Copy`
    /// settings. Each call keeps one copy, so read it once while registering.
    pub fn text(&self, name: &str) -> Result<&'static str, ManifestError> {
        self.get(name, "string", |value| match value {
            ConfigValue::String(value) => Some(&*value.clone().leak()),
            _ => None,
        })
    }
}

type Register = dyn Fn(&mut Brick, &Settings) -> Result<(), ManifestError>;

/// A brick written in Rust, together with its own `brick.toml`.
pub struct NativeBrick {
    manifest: BrickManifest,
    events: Vec<Exported>,
    writes: Vec<(&'static str, WriteBinding)>,
    register: Box<Register>,
}

struct Exported {
    name: &'static str,
    fields: &'static [(&'static str, FieldType)],
    event: EventType,
}

struct WriteBinding {
    event: EventType,
    make: MakeEvent,
}

fn make_event<E: Published>(args: &ControlArgs) -> Option<PendingEvent> {
    let event = E::from_control(args)?;
    Some(Box::new(move |input| input.send(event)))
}

impl Borrow<BrickManifest> for NativeBrick {
    fn borrow(&self) -> &BrickManifest {
        &self.manifest
    }
}

impl NativeBrick {
    /// Give it the brick's own manifest, with `include_str!`, so the two travel
    /// together. `file` is used in diagnostics.
    pub fn new(
        file: &str,
        manifest: &str,
        register: impl Fn(&mut Brick, &Settings) -> Result<(), ManifestError> + 'static,
    ) -> Result<Self, ManifestError> {
        Ok(Self {
            manifest: BrickManifest::parse(file, manifest)?,
            events: Vec::new(),
            writes: Vec::new(),
            register: Box::new(register),
        })
    }

    /// Exports an event. Export every event the manifest declares.
    pub fn exports<E: Published>(mut self) -> Self {
        self.events.push(Exported {
            name: E::NAME,
            fields: E::FIELDS,
            event: EventType::of::<E>(),
        });
        self
    }

    /// Binds a write control to the exported event it sends.
    pub fn writes<E: Published>(mut self, control: &'static str) -> Self {
        self.writes.push((
            control,
            WriteBinding {
                event: EventType::of::<E>(),
                make: make_event::<E>,
            },
        ));
        self
    }

    fn wrong(&self, message: String, hint: &'static str) -> ManifestError {
        ManifestError::contract(self.manifest.file(), message, hint)
    }

    fn bind_controls(&self, config: &Config, bus: &mut ControlBus) -> Result<(), ManifestError> {
        let manifest = &self.manifest;
        let mut writes = BTreeMap::new();
        for (name, binding) in &self.writes {
            let Some(Control::Write { event, .. }) = manifest.controls().get(*name) else {
                return Err(self.wrong(
                    format!("Rust binds write control {name}, which is not declared as a write"),
                    "Bind only the write controls declared in the manifest.",
                ));
            };
            if !self
                .events
                .iter()
                .any(|exported| exported.name == event && exported.event == binding.event)
            {
                return Err(self.wrong(
                    format!(
                        "write control {name} binds {}, but declares event {event}",
                        binding.event.name()
                    ),
                    "Bind the declared, exported Rust event with writes().",
                ));
            }
            if writes.insert(*name, binding.make).is_some() {
                return Err(self.wrong(
                    format!("Rust binds write control {name} twice"),
                    "Bind each write control once.",
                ));
            }
        }
        for (name, control) in manifest.controls() {
            let bound = match control {
                Control::Read { config: key, .. } => config
                    .get(key)
                    .map(|value| BoundControl::Read(value.into()))
                    .ok_or_else(|| {
                        self.wrong(
                            format!("read control {name} has no config value for {key}"),
                            "Set the read control to a declared config field.",
                        )
                    })?,
                Control::Write { params, .. } => BoundControl::Write {
                    params: params.clone(),
                    make: *writes.get(name.as_str()).ok_or_else(|| {
                        self.wrong(
                            format!("write control {name} has no Rust event binding"),
                            "Bind the declared event with writes().",
                        )
                    })?,
                },
            };
            bus.add(manifest.name(), name, bound);
        }
        for (capability, exports) in manifest.capabilities() {
            for name in &exports.controls {
                bus.export(capability, manifest.name(), name);
            }
        }
        Ok(())
    }

    /// The exported events are the declared ones, field by field.
    fn check_events(&self) -> Result<(), ManifestError> {
        let declared = self.manifest.events();
        let mut exported = BTreeSet::new();
        for event in &self.events {
            let name = event.name;
            let Some(schema) = declared.get(name) else {
                return Err(self.wrong(
                    format!("the Rust brick exports event {name}, which is not declared"),
                    "Declare the event under [events], or stop exporting it.",
                ));
            };
            // A Rust field named after a keyword is written `r#type`.
            let plain = |name: &'static str| name.strip_prefix("r#").unwrap_or(name);
            let fields = event.fields.iter().map(|(name, kind)| (plain(name), *kind));
            let wanted = schema
                .fields
                .iter()
                .map(|(name, kind)| (name.as_str(), *kind));
            let (fields, wanted): (BTreeMap<_, _>, BTreeMap<_, _>) =
                (fields.collect(), wanted.collect());
            if fields != wanted {
                return Err(self.wrong(
                    format!(
                        "event {name} has fields {fields:?} in Rust, but {wanted:?} are declared"
                    ),
                    "Give both the same field names and types.",
                ));
            }
            if !exported.insert(name) {
                return Err(self.wrong(
                    format!("the Rust brick exports event {name} twice"),
                    "Export each event once.",
                ));
            }
        }
        match declared
            .keys()
            .find(|name| !exported.contains(name.as_str()))
        {
            Some(name) => Err(self.wrong(
                format!("event {name} is declared, but the Rust brick does not export it"),
                "Call exports() for it, or remove the declaration.",
            )),
            None => Ok(()),
        }
    }

    /// The registered systems are the declared ones, in the same slot and order and
    /// with the same events.
    fn check_systems(&self, registered: &[&Registration]) -> Result<(), ManifestError> {
        let declared = self.manifest.systems();
        let mut seen = BTreeSet::new();
        for system in registered {
            let placement = system.placement();
            let name = &placement.name;
            if !seen.insert(name) {
                return Err(self.wrong(
                    format!("the Rust brick registers system {name} twice"),
                    "Register each system once.",
                ));
            }
            let Some(wanted) = declared.get(name) else {
                return Err(self.wrong(
                    format!("the Rust brick registers system {name}, which is not declared"),
                    "Declare the system under [systems], or stop registering it.",
                ));
            };
            let sorted = |names: &[String]| names.iter().cloned().collect::<BTreeSet<_>>();
            let (here, there) = (sorted(&placement.after), sorted(&wanted.after));
            if placement.slot != wanted.phase || here != there {
                return Err(self.wrong(
                    format!(
                        "system {name} runs in {:?} after {here:?} in Rust, but {:?} after {there:?} is declared",
                        placement.slot, wanted.phase
                    ),
                    "Give both the same phase and order. The game can still change them.",
                ));
            }
            for (verb, events, wanted) in [
                ("receives", system.receives(), &wanted.receives),
                ("sends", system.sends(), &wanted.sends),
            ] {
                let events = self.names(name, verb, events)?;
                let wanted: BTreeSet<_> = wanted.iter().map(|own| own.name.as_str()).collect();
                if events != wanted {
                    return Err(self.wrong(
                        format!(
                            "system {name} {verb} {events:?} in Rust, but {wanted:?} is declared"
                        ),
                        "List exactly the events the system asks for.",
                    ));
                }
            }
        }
        let missing = declared.keys().find(|name| !seen.contains(name));
        match missing {
            Some(name) => Err(self.wrong(
                format!("system {name} is declared, but the Rust brick does not register it"),
                "Register the system, or remove the declaration.",
            )),
            None => Ok(()),
        }
    }

    fn names(
        &self,
        system: &str,
        verb: &str,
        events: &[EventType],
    ) -> Result<BTreeSet<&str>, ManifestError> {
        let name = |event: &EventType| {
            let own = self.events.iter().find(|own| own.event == *event);
            own.map(|own| own.name).ok_or_else(|| {
                self.wrong(
                    format!(
                        "system {system} {verb} {}, which this brick does not export",
                        event.name()
                    ),
                    "Use only the brick's own exported events.",
                )
            })
        };
        events.iter().map(name).collect()
    }
}

/// Makes a game ready to start from its `game.toml`: selects its bricks, checks each
/// against its own manifest, and applies the game's config, phases and order. Nothing
/// has run yet. Define the entities, then call `initialize`.
///
/// ```
/// use std::collections::BTreeMap;
/// use eng_brick::{GameManifest, NativeBrick, link, publish};
/// use eng_core::{FrameCount, Writer};
///
/// publish!(Gust { strength: i64 });
///
/// // In a real brick this is include_str!("../brick.toml").
/// let wind = NativeBrick::new("wind/brick.toml", r#"
///     name = "wind"
///     version = "1.0.0"
///     [config.strength]
///     type = "i64"
///     default = 1
///     [events.Gust.fields]
///     strength = "i64"
///     [systems.blow]
///     phase = "simulate"
///     sends = ["wind/Gust"]
/// "#, |brick, settings| {
///     let strength = settings.i64("strength")?;
///     brick.simulate("blow", move |mut out: Writer<Gust>| {
///         out.send(Gust { strength });
///         Ok(())
///     });
///     Ok(())
/// })?.exports::<Gust>();
///
/// let game = GameManifest::parse("game.toml", r#"
///     [bricks.wind]
///     version = "1.0.0"
///     config = { strength = 5 }
/// "#)?;
///
/// struct Kite { height: i64 }
/// let mut builder = link(&game, &[wind], &BTreeMap::new())?;
/// builder.entity("kite", |kite| {
///     kite.uses("wind").at_start(Kite { height: 0 });
///     kite.on(|kite: &mut Kite, gust: &Gust, _| {
///         kite.height += gust.strength;
///         Ok(())
///     });
/// });
/// builder.initialize()?.run(FrameCount(3))?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn link(
    game: &GameManifest,
    bricks: &[NativeBrick],
    launch: &BTreeMap<String, Config>,
) -> Result<LinkedGame, ManifestError> {
    let plan = resolve(game, bricks, launch)?;
    let mut builder = RuntimeBuilder::new();
    let mut controls = ControlBus::default();
    let mut owners = BTreeMap::new();
    for (name, planned) in plan.bricks() {
        // Resolving made sure there is exactly one.
        let chosen = bricks.iter().filter(|brick| {
            brick.manifest.name() == name && brick.manifest.version() == planned.version
        });
        for brick in chosen {
            brick.check_events()?;
            brick.bind_controls(&planned.config, &mut controls)?;
            for event in &brick.events {
                if let Some(other) = owners.insert(event.event, name) {
                    return Err(brick.wrong(
                        format!(
                            "{name} and {other} export the same Rust event {}",
                            event.event.name()
                        ),
                        "Give each brick its own event type. Bricks share nothing.",
                    ));
                }
            }
            let settings = Settings {
                file: brick.manifest.file(),
                config: &planned.config,
            };
            let mut registered = Ok(());
            builder.import(name, |to| registered = (brick.register)(to, &settings));
            registered?;
            let systems = builder.systems().iter();
            let own: Vec<_> = systems
                .filter(|system| system.placement().brick == *name)
                .collect();
            brick.check_systems(&own)?;
        }
    }
    builder.expect_exports(owners.into_keys());
    for placement in &plan.placements {
        builder.adjust(&placement.brick, &placement.name, |system| {
            system.unordered();
            if let Some(phase) = tick_phase(placement.slot) {
                system.phase(phase);
            }
            for name in &placement.after {
                system.after(name);
            }
            for name in &placement.after_bricks {
                system.after_brick(name);
            }
            system
        });
    }
    Ok(LinkedGame::new(builder, controls))
}

fn tick_phase(slot: Slot) -> Option<Phase> {
    match slot {
        Slot::Prepare => Some(Phase::Prepare),
        Slot::Simulate => Some(Phase::Simulate),
        Slot::React => Some(Phase::React),
        Slot::Startup | Slot::Draw => None,
    }
}
