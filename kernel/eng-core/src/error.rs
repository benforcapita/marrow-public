use std::fmt;
use std::panic::Location;

use crate::Tick;

/// When a system runs, in this order. `Draw` is not part of a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    Startup,
    Prepare,
    Simulate,
    React,
    Draw,
}

/// The parts of a tick. Every tick runs all three in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Prepare,
    Simulate,
    React,
}

impl From<Phase> for Slot {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Prepare => Self::Prepare,
            Phase::Simulate => Self::Simulate,
            Phase::React => Self::React,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemError {
    pub code: &'static str,
    pub message: String,
    pub hint: &'static str,
    pub location: Option<(&'static str, u32)>,
}

impl SystemError {
    /// Records the file and line of the caller.
    #[track_caller]
    pub fn new(code: &'static str, message: impl Into<String>, hint: &'static str) -> Self {
        let caller = Location::caller();
        Self {
            code,
            message: message.into(),
            hint,
            location: Some((caller.file(), caller.line())),
        }
    }
}

/// The one shape every kernel failure has. Absent fields do not apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    pub code: &'static str,
    pub message: String,
    pub hint: &'static str,
    pub slot: Option<Slot>,
    /// The `brick/system`, or the kind of entity, that failed.
    pub system: Option<String>,
    pub tick: Option<Tick>,
    /// What the failing system or entity returned.
    pub cause: Option<Box<SystemError>>,
}

impl RuntimeError {
    /// Builds a kernel-shaped failure. Public so hosts attaching a
    /// `StartupPlan` (scene loading) can fail startup with a structured error.
    pub fn new(code: &'static str, message: impl Into<String>, hint: &'static str) -> Self {
        Self {
            code,
            message: message.into(),
            hint,
            slot: None,
            system: None,
            tick: None,
            cause: None,
        }
    }

    pub(crate) fn from_system(slot: Slot, system: &str, tick: Tick, cause: SystemError) -> Self {
        Self {
            slot: Some(slot),
            system: Some(system.into()),
            tick: Some(tick),
            cause: Some(Box::new(cause.clone())),
            ..Self::new("runtime.system_failed", cause.message, cause.hint)
        }
    }

    pub(crate) fn from_entity(kind: &str, tick: Tick, cause: SystemError) -> Self {
        Self {
            system: Some(kind.into()),
            tick: Some(tick),
            cause: Some(Box::new(cause.clone())),
            ..Self::new("runtime.entity_failed", cause.message, cause.hint)
        }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} {}", self.code, self.message, self.hint)
    }
}

impl std::error::Error for RuntimeError {}
