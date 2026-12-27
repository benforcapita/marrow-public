//! Deterministic headless runtime. System registration is frozen at startup.
//!
//! Bricks and entities never touch each other:
//!
//! - A **brick** is a set of systems. It reads events and sends events. It cannot
//!   see, change or create an entity, and it remembers nothing between ticks.
//! - An **entity** subscribes to events and changes its own values, nothing else.
//!   Everything a game remembers is in those values.
//! - The **runtime** creates and removes entities.
#![deny(exported_private_dependencies)]

mod ecs;
mod error;
mod events;
mod runtime;
mod schedule;

pub use ecs::adapter::entity::{Entity, EntitySnapshot, InspectValue, Kind, Me};
pub use ecs::adapter::startup::{EntityResolver, StartupContext, StartupPlan};
pub use ecs::adapter::system::{Param, ReadSystem, System};
pub use error::{Phase, RuntimeError, Slot, SystemError};
#[doc(hidden)]
pub use events::Sealed;
pub use events::{Event, EventType, Reader, Value, Writer};
pub use runtime::{Brick, Runtime, RuntimeBuilder, TickInput};
pub use schedule::{Order, Placement, Recommended, Registration, order};

pub const TICKS_PER_SECOND: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameCount(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick(pub u64);

/// Cumulative completed frames, not the size of the last batch.
///
/// ```
/// use eng_core::{FrameCount, RunReport};
/// let report = RunReport { frames: FrameCount(120) };
/// assert_eq!(report.frames, FrameCount(120));
/// ```
///
/// ```compile_fail,E0308
/// use eng_core::{RunReport, Tick};
/// let report = RunReport { frames: Tick(120) };
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunReport {
    pub frames: FrameCount,
}
