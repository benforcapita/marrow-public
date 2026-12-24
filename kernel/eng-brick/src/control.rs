use std::collections::BTreeMap;
use std::fmt;

use eng_core::{
    Entity, FrameCount, Kind, RunReport, Runtime, RuntimeBuilder, RuntimeError, Tick, TickInput,
};

use crate::{ConfigValue, FieldType};

#[derive(Clone, Debug, PartialEq)]
pub enum ControlValue {
    Bool(bool),
    I64(i64),
    U64(u64),
    F32(f32),
    String(String),
    Entity(Entity),
}

impl ControlValue {
    fn kind(&self) -> FieldType {
        match self {
            Self::Bool(_) => FieldType::Bool,
            Self::I64(_) => FieldType::I64,
            Self::U64(_) => FieldType::U64,
            Self::F32(_) => FieldType::F32,
            Self::String(_) => FieldType::String,
            Self::Entity(_) => FieldType::Entity,
        }
    }
}

impl From<&ConfigValue> for ControlValue {
    fn from(value: &ConfigValue) -> Self {
        match value {
            ConfigValue::Bool(value) => Self::Bool(*value),
            ConfigValue::I64(value) => Self::I64(*value),
            ConfigValue::U64(value) => Self::U64(*value),
            ConfigValue::String(value) => Self::String(value.clone()),
        }
    }
}

pub type ControlArgs = BTreeMap<String, ControlValue>;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ControlError {
    pub code: &'static str,
    pub message: String,
    pub hint: &'static str,
}

impl ControlError {
    fn invalid(message: String, hint: &'static str) -> Self {
        Self {
            code: "control.invalid_params",
            message,
            hint,
        }
    }
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} {}", self.code, self.message, self.hint)
    }
}

impl std::error::Error for ControlError {}

pub(crate) type PendingEvent = Box<dyn FnOnce(&mut TickInput<'_>) + Send>;
pub(crate) type MakeEvent = fn(&ControlArgs) -> Option<PendingEvent>;

pub(crate) enum BoundControl {
    Read(ControlValue),
    Write {
        params: BTreeMap<String, FieldType>,
        make: MakeEvent,
    },
}

/// The host's controls for one linked game. Systems receive no access to it.
#[derive(Default)]
pub struct ControlBus {
    concrete: BTreeMap<String, BTreeMap<String, BoundControl>>,
    public: BTreeMap<String, BTreeMap<String, String>>,
    pending: BTreeMap<u64, Vec<PendingEvent>>,
    opened: u64,
}

impl ControlBus {
    pub(crate) fn add(&mut self, brick: &str, name: &str, control: BoundControl) {
        self.concrete
            .entry(brick.into())
            .or_default()
            .insert(name.into(), control);
    }

    pub(crate) fn export(&mut self, capability: &str, brick: &str, name: &str) {
        self.public
            .entry(capability.into())
            .or_default()
            .insert(name.into(), brick.into());
    }

    fn lookup(&self, address: &str) -> Result<&BoundControl, ControlError> {
        address
            .split_once('/')
            .and_then(|(owner, name)| {
                let brick = if let Some(capability) = owner.strip_prefix("cap:") {
                    self.public.get(capability)?.get(name)?.as_str()
                } else {
                    owner
                };
                self.concrete.get(brick)?.get(name)
            })
            .ok_or_else(|| ControlError {
                code: "control.unknown",
                message: format!("no linked control at {address:?}"),
                hint: "Use brick/control or an exported cap:capability/control.",
            })
    }

    /// Answers from the linked brick's merged config. A read takes no arguments.
    pub fn read(&self, address: &str, args: &ControlArgs) -> Result<ControlValue, ControlError> {
        match self.lookup(address)? {
            BoundControl::Read(value) if args.is_empty() => Ok(value.clone()),
            BoundControl::Read(_) => Err(ControlError::invalid(
                format!("{address} takes no parameters"),
                "Remove the arguments to this read control.",
            )),
            BoundControl::Write { .. } => Err(ControlError::invalid(
                format!("{address} is a write control"),
                "Enqueue this control with a tick instead.",
            )),
        }
    }

    /// Validates a write now and queues its event for a future tick. Calls
    /// assigned to the same tick are sent in the order the host queues them.
    fn enqueue(
        &mut self,
        address: &str,
        tick: Tick,
        args: &ControlArgs,
    ) -> Result<(), ControlError> {
        let BoundControl::Write { params, make } = self.lookup(address)? else {
            return Err(ControlError::invalid(
                format!("{address} is a read control"),
                "Call this read control without a tick.",
            ));
        };
        if tick.0 <= self.opened {
            return Err(ControlError::invalid(
                format!(
                    "{address} cannot be assigned to tick {}; tick {} has already opened",
                    tick.0, self.opened
                ),
                "Assign the control to a future tick.",
            ));
        }
        for (name, kind) in params {
            if args.get(name).is_none_or(|arg| arg.kind() != *kind) {
                return Err(ControlError::invalid(
                    format!("{address} requires parameter {name:?} of type {kind:?}"),
                    "Supply all declared parameters with their exact types.",
                ));
            }
        }
        if let Some(name) = args.keys().find(|name| !params.contains_key(*name)) {
            return Err(ControlError::invalid(
                format!("{address} has no parameter {name:?}"),
                "Remove the extra parameter.",
            ));
        }
        let event = make(args).ok_or_else(|| {
            ControlError::invalid(
                format!("{address} could not construct its event"),
                "Check that the native event constructor matches the declared parameters.",
            )
        })?;
        self.pending.entry(tick.0).or_default().push(event);
        Ok(())
    }

    fn open(&mut self, tick: Tick, input: &mut TickInput<'_>) {
        self.opened = tick.0;
        if let Some(events) = self.pending.remove(&tick.0) {
            for event in events {
                event(input);
            }
        }
    }
}

/// A game whose native bricks and controls have been checked but not started.
pub struct LinkedGame {
    builder: RuntimeBuilder,
    controls: ControlBus,
}

impl LinkedGame {
    pub(crate) fn new(builder: RuntimeBuilder, controls: ControlBus) -> Self {
        Self { builder, controls }
    }

    /// Defines an entity kind before the game starts.
    pub fn entity<V: Send + Sync + 'static>(
        &mut self,
        name: impl Into<String>,
        define: impl FnOnce(&mut Kind<V>),
    ) {
        self.builder.entity(name, define);
    }

    pub fn initialize(self) -> Result<LinkedRuntime, RuntimeError> {
        Ok(LinkedRuntime {
            runtime: self.builder.initialize()?,
            controls: self.controls,
        })
    }
}

/// The running game and its host-only controls. Every step drains its assigned inputs.
pub struct LinkedRuntime {
    runtime: Runtime,
    controls: ControlBus,
}

impl LinkedRuntime {
    pub fn controls(&self) -> &ControlBus {
        &self.controls
    }

    pub fn enqueue(
        &mut self,
        address: &str,
        tick: Tick,
        args: &ControlArgs,
    ) -> Result<(), ControlError> {
        if self.runtime.is_failed() {
            return Err(ControlError {
                code: "runtime.failed",
                message: format!("cannot enqueue {address:?}: the runtime already failed"),
                hint: "Fix the first error and start a new runtime.",
            });
        }
        self.controls.enqueue(address, tick, args)
    }

    pub fn step(&mut self) -> Result<RunReport, RuntimeError> {
        self.run(FrameCount(1))
    }

    pub fn run(&mut self, frames: FrameCount) -> Result<RunReport, RuntimeError> {
        self.run_with_input(frames, |_, _| {})
    }

    /// Adds game input before the queued controls for each tick.
    pub fn run_with_input(
        &mut self,
        frames: FrameCount,
        mut supply: impl FnMut(Tick, &mut TickInput<'_>),
    ) -> Result<RunReport, RuntimeError> {
        self.runtime.run_with_input(frames, |tick, input| {
            supply(tick, input);
            self.controls.open(tick, input);
        })
    }

    pub fn draw(&mut self) -> Result<(), RuntimeError> {
        self.runtime.draw()
    }
}
