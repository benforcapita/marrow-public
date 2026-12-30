use std::collections::BTreeSet;

use crate::ecs::adapter::entity::AnyKind;
use crate::ecs::adapter::startup::StartupPlan;
use crate::ecs::adapter::{Runner, system};
use crate::schedule::plan;
use crate::{
    Event, EventType, FrameCount, Kind, ReadSystem, Recommended, Registration, RunReport,
    RuntimeError, Slot, System, Tick,
};

/// Collects a game's bricks and its kinds of entity. Starting the game consumes it.
///
/// ```compile_fail,E0382
/// use eng_core::RuntimeBuilder;
/// let mut builder = RuntimeBuilder::new();
/// let runtime = builder.initialize();
/// builder.import("late", |_| {});
/// ```
#[derive(Default)]
pub struct RuntimeBuilder {
    bricks: BTreeSet<String>,
    problem: Option<RuntimeError>,
    systems: Vec<Registration>,
    kinds: Vec<Box<dyn AnyKind>>,
    exports: Option<BTreeSet<EventType>>,
    startup_plan: Option<StartupPlan>,
}

impl RuntimeBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a brick. Its systems belong to `name`, and the game orders bricks by it.
    pub fn import(&mut self, name: impl Into<String>, register: impl FnOnce(&mut Brick)) {
        let name = name.into();
        if !self.bricks.insert(name.clone()) {
            self.problem.get_or_insert_with(|| {
                RuntimeError::new(
                    "runtime.duplicate_brick",
                    format!("Brick {name} is imported twice."),
                    "Import it once.",
                )
            });
            return;
        }
        register(&mut Brick {
            name,
            systems: &mut self.systems,
        });
    }

    /// Defines a kind of entity: its values, and how it reacts to events.
    /// See [`Kind`].
    pub fn entity<V: Send + Sync + 'static>(
        &mut self,
        name: impl Into<String>,
        define: impl FnOnce(&mut Kind<V>),
    ) {
        let mut kind = Kind::new(name.into());
        define(&mut kind);
        self.kinds.push(Box::new(kind));
    }

    /// Lists every event the game's bricks export. The game then does not start if an
    /// entity subscribes to an exported event that is not listed, because it would
    /// never come. Calling it again adds to the list.
    pub fn expect_exports(&mut self, events: impl IntoIterator<Item = EventType>) {
        self.exports
            .get_or_insert_with(BTreeSet::new)
            .extend(events);
    }

    /// Attaches a host-only startup plan (scene loading) that runs once inside
    /// `initialize`, after brick startup systems and `at_start` entities,
    /// strictly before tick 0. Attaching a second plan fails `initialize`:
    ///
    /// ```
    /// use eng_core::{RuntimeBuilder, StartupPlan};
    /// let mut game = RuntimeBuilder::new();
    /// game.with_startup_plan(StartupPlan::new(|_| Ok(())));
    /// game.with_startup_plan(StartupPlan::new(|_| Ok(())));
    /// let error = match game.initialize() {
    ///     Err(error) => error,
    ///     Ok(_) => panic!("accepted two startup plans"),
    /// };
    /// assert_eq!(error.code, "runtime.duplicate_startup_plan");
    /// ```
    ///
    /// It is host-only. A brick can never reach it:
    ///
    /// ```compile_fail,E0277
    /// use eng_core::{RuntimeBuilder, StartupPlan};
    /// RuntimeBuilder::new().import("bad", |brick| {
    ///     brick.simulate("peek", |_: StartupPlan| Ok(()));
    /// });
    /// ```
    pub fn with_startup_plan(&mut self, plan: StartupPlan) -> &mut Self {
        if self.startup_plan.is_some() {
            self.problem.get_or_insert_with(|| {
                RuntimeError::new(
                    "runtime.duplicate_startup_plan",
                    "Two startup plans are attached.",
                    "Attach one startup plan.",
                )
            });
        } else {
            self.startup_plan = Some(plan);
        }
        self
    }

    /// Every system imported so far.
    pub fn systems(&self) -> &[Registration] {
        &self.systems
    }

    /// Changes the phase or order an imported brick recommends for one of its systems.
    /// Startup and draw systems keep their slot: only prepare, simulate and react
    /// can be exchanged.
    pub fn adjust(
        &mut self,
        brick: &str,
        system: &str,
        change: impl FnOnce(&mut Registration) -> &mut Registration,
    ) {
        let found = self
            .systems
            .iter_mut()
            .find(|other| other.placement.brick == brick && other.placement.name == system);
        match found {
            Some(found) => {
                let was = found.placement.slot;
                let full_name = found.placement.full_name();
                change(found);
                let fixed = matches!(was, Slot::Startup | Slot::Draw);
                if fixed && found.placement.slot != was {
                    // Keep the placement honest for anything reading systems().
                    found.placement.slot = was;
                    self.problem.get_or_insert_with(|| {
                        RuntimeError::new(
                            "schedule.fixed_phase",
                            format!("{full_name} runs in {was:?} and cannot move to a tick phase."),
                            "Remove the phase change. Only prepare, simulate and react can be exchanged.",
                        )
                    });
                }
            }
            None => {
                self.problem.get_or_insert_with(|| {
                    RuntimeError::new(
                        "schedule.unknown_system",
                        format!("There is no {brick}/{system} to adjust."),
                        "Import the brick first and check both names.",
                    )
                });
            }
        }
    }

    pub fn initialize(self) -> Result<Runtime, RuntimeError> {
        if let Some(problem) = self.problem {
            return Err(problem);
        }
        let kinds = check(self.kinds, &self.bricks, self.exports.as_ref())?;
        Ok(Runtime {
            runner: Runner::start(
                plan(self.systems, &self.bricks)?,
                kinds,
                self.exports,
                self.startup_plan,
            )?,
            report: RunReport {
                frames: FrameCount(0),
            },
            failed: false,
        })
    }
}

/// Sorts kinds by name, so the order they were defined in never matters.
fn check(
    mut kinds: Vec<Box<dyn AnyKind>>,
    bricks: &BTreeSet<String>,
    exports: Option<&BTreeSet<EventType>>,
) -> Result<Vec<Box<dyn AnyKind>>, RuntimeError> {
    kinds.sort_by(|a, b| a.name().cmp(b.name()));
    for (index, kind) in kinds.iter().enumerate() {
        let name = kind.name();
        let (values, type_name) = kind.values();
        let twin = kinds[..index]
            .iter()
            .find(|other| other.name() == name || other.values().0 == values);
        if let Some(twin) = twin {
            return Err(RuntimeError::new(
                "entity.duplicate_kind",
                format!(
                    "{} and {name} share a name or the values {type_name}.",
                    twin.name()
                ),
                "Give each kind of entity its own name and its own type.",
            ));
        }
        if let Some(brick) = kind.uses().iter().find(|brick| !bricks.contains(*brick)) {
            return Err(RuntimeError::new(
                "entity.unknown_brick",
                format!("{name} uses brick {brick}, which is not imported."),
                "Import the brick, or remove it from uses().",
            ));
        }
        let missing = exports.and_then(|exports| {
            let mut events = kind.events().iter();
            events.find(|event| event.exported() && !exports.contains(*event))
        });
        if let Some(event) = missing {
            return Err(RuntimeError::new(
                "entity.unknown_event",
                format!(
                    "{name} subscribes to {}, but no brick in this game exports it.",
                    event.name()
                ),
                "Select its brick in game.toml, or subscribe to the brick you selected instead.",
            ));
        }
    }
    Ok(kinds)
}

/// The systems of one brick. This is all a brick gets: it cannot reach an entity,
/// define one, see another brick or remember anything between ticks.
///
/// ```
/// use eng_core::{Entity, RuntimeBuilder, Tick, Writer, event};
/// event!(Gust { strength: i64 });
/// RuntimeBuilder::new().import("wind", |brick| {
///     let strongest = 3;
///     brick.simulate("blow", move |tick: Tick, mut out: Writer<Gust>| {
///         out.send(Gust { strength: tick.0 as i64 % strongest });
///         Ok(())
///     });
/// });
/// ```
///
/// A system that asks for an entity's values does not compile:
///
/// ```compile_fail,E0277
/// use eng_core::RuntimeBuilder;
/// struct Enemy;
/// RuntimeBuilder::new().import("wind", |brick| {
///     brick.simulate("blow", |_: &mut Enemy| Ok(()));
/// });
/// ```
///
/// Nor does a system that keeps something for later. Only fixed `Copy` constants
/// may go in, such as the `3` above. State belongs in an entity's values:
///
/// ```compile_fail,E0277
/// use eng_core::RuntimeBuilder;
/// use std::sync::atomic::{AtomicU64, Ordering};
/// RuntimeBuilder::new().import("wind", |brick| {
///     let count = AtomicU64::new(0);
///     brick.simulate("blow", move || {
///         count.fetch_add(1, Ordering::Relaxed);
///         Ok(())
///     });
/// });
/// ```
///
/// Nor does a brick that defines an entity:
///
/// ```compile_fail,E0599
/// use eng_core::RuntimeBuilder;
/// struct Enemy;
/// RuntimeBuilder::new().import("wind", |brick| {
///     brick.entity("enemy", |_: &mut eng_core::Kind<Enemy>| {});
/// });
/// ```
pub struct Brick<'a> {
    name: String,
    systems: &'a mut Vec<Registration>,
}

impl Brick<'_> {
    fn add<M>(
        &mut self,
        slot: Slot,
        name: impl Into<String>,
        system: impl System<M>,
    ) -> Recommended<'_> {
        let install = system::install(system);
        Recommended {
            registration: self.systems.push_mut(Registration::new(
                slot,
                self.name.clone(),
                name.into(),
                install,
            )),
        }
    }

    /// Runs once, at tick zero.
    pub fn startup<M>(
        &mut self,
        name: impl Into<String>,
        system: impl System<M>,
    ) -> Recommended<'_> {
        self.add(Slot::Startup, name, system)
    }

    /// Runs first in every tick. Recommended for input and decisions.
    pub fn prepare<M>(
        &mut self,
        name: impl Into<String>,
        system: impl System<M>,
    ) -> Recommended<'_> {
        self.add(Slot::Prepare, name, system)
    }

    /// Runs second in every tick. Recommended for movement and collision. A
    /// brick cannot name another brick, nor change the phase it chose:
    ///
    /// ```compile_fail,E0599
    /// use eng_core::{RuntimeBuilder, SystemError};
    /// RuntimeBuilder::new().import("wind", |brick| {
    ///     brick
    ///         .simulate("blow", || -> Result<(), SystemError> { Ok(()) })
    ///         .after_brick("storm");
    /// });
    /// ```
    ///
    /// ```compile_fail,E0599
    /// use eng_core::{Phase, RuntimeBuilder, SystemError};
    /// RuntimeBuilder::new().import("wind", |brick| {
    ///     brick
    ///         .startup("rise", || -> Result<(), SystemError> { Ok(()) })
    ///         .phase(Phase::Simulate);
    /// });
    /// ```
    pub fn simulate<M>(
        &mut self,
        name: impl Into<String>,
        system: impl System<M>,
    ) -> Recommended<'_> {
        self.add(Slot::Simulate, name, system)
    }

    /// Runs last in every tick. Recommended for damage, score and cameras.
    pub fn react<M>(&mut self, name: impl Into<String>, system: impl System<M>) -> Recommended<'_> {
        self.add(Slot::React, name, system)
    }

    /// Runs when the host calls `Runtime::draw`, outside any tick, and can only read.
    ///
    /// ```
    /// use eng_core::{Reader, RuntimeBuilder, event};
    /// event!(Shown { frame: u64 });
    /// RuntimeBuilder::new().import("screen", |brick| {
    ///     brick.draw("bodies", |_: Reader<Shown>| Ok(()));
    /// });
    /// ```
    ///
    /// ```compile_fail,E0277
    /// use eng_core::{RuntimeBuilder, Writer, event};
    /// event!(Shown { frame: u64 });
    /// RuntimeBuilder::new().import("screen", |brick| {
    ///     brick.draw("bodies", |_: Writer<Shown>| Ok(()));
    /// });
    /// ```
    pub fn draw<M>(
        &mut self,
        name: impl Into<String>,
        system: impl ReadSystem<M>,
    ) -> Recommended<'_> {
        self.add(Slot::Draw, name, system)
    }
}

pub struct Runtime {
    runner: Runner,
    report: RunReport,
    failed: bool,
}

/// Host input for the tick about to start. Not a brick system parameter.
pub struct TickInput<'a>(&'a mut Runner);

impl TickInput<'_> {
    /// Adds an event after those sent last tick, before this tick's delivery.
    #[track_caller]
    pub fn send<E: Event>(&mut self, event: E) {
        self.0.send_input(event, std::panic::Location::caller());
    }
}

impl Runtime {
    /// Whether a failure has permanently stopped this runtime.
    pub fn is_failed(&self) -> bool {
        self.failed
    }

    /// Last completed tick (`Tick(0)` before the first step).
    pub fn tick(&self) -> Tick {
        Tick(self.report.frames.0)
    }

    /// Host-only read snapshot of all living entities in deterministic order
    /// (kind name, then creation order). Never reachable from brick systems.
    ///
    /// ```compile_fail,E0277
    /// use eng_core::{Runtime, RuntimeBuilder};
    /// RuntimeBuilder::new().import("bad", |brick| {
    ///     brick.simulate("peek", |_: &Runtime| Ok(()));
    /// });
    /// ```
    pub fn inspect(&self) -> Result<Vec<crate::EntitySnapshot>, RuntimeError> {
        self.reject_failed()?;
        Ok(self.runner.inspect())
    }

    /// Names of all entity kinds defined on this runtime, in deterministic order.
    pub fn entity_kinds(&self) -> Vec<String> {
        self.runner.kind_names()
    }

    /// Reconstructs an entity handle from its host wire representation.
    ///
    /// Host-only on `&Runtime` so bricks cannot fabricate entity IDs from raw bits.
    ///
    /// ```compile_fail,E0624
    /// let _ = eng_core::Entity::from_bits(1);
    /// ```
    pub fn entity_from_bits(&self, bits: u64) -> Option<crate::Entity> {
        crate::Entity::from_bits(bits)
    }

    pub fn step(&mut self) -> Result<RunReport, RuntimeError> {
        self.run(FrameCount(1))
    }

    /// Reject an overflowing batch before the first callback. A system failure
    /// cannot be retried because its earlier writes may already be visible.
    pub fn run(&mut self, frames: FrameCount) -> Result<RunReport, RuntimeError> {
        self.run_with_input(frames, |_, _| {})
    }

    /// Supplies host events at the opening of each tick, before any system runs.
    pub fn run_with_input(
        &mut self,
        frames: FrameCount,
        mut supply: impl FnMut(Tick, &mut TickInput<'_>),
    ) -> Result<RunReport, RuntimeError> {
        self.reject_failed()?;
        let end = self.report.frames.0.checked_add(frames.0).ok_or_else(|| {
            RuntimeError::new(
                "runtime.tick_overflow",
                "The tick count would overflow.",
                "Request fewer frames.",
            )
        })?;
        // Leave the runtime poisoned if a callback returns an error or unwinds.
        self.failed = true;
        while self.report.frames.0 < end {
            let next = Tick(self.report.frames.0 + 1);
            supply(next, &mut TickInput(&mut self.runner));
            self.runner.step(next)?;
            self.report.frames = FrameCount(next.0);
        }
        self.failed = false;
        Ok(self.report)
    }

    /// Shows what the latest tick sent. Call it as often as the screen needs, or never.
    pub fn draw(&mut self) -> Result<(), RuntimeError> {
        self.reject_failed()?;
        self.failed = true;
        self.runner.draw()?;
        self.failed = false;
        Ok(())
    }

    fn reject_failed(&self) -> Result<(), RuntimeError> {
        if self.is_failed() {
            return Err(RuntimeError::new(
                "runtime.failed",
                "The runtime already failed.",
                "Fix the first error and start a new runtime.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_rejects_the_whole_batch_without_poisoning() -> Result<(), RuntimeError> {
        let mut run = RuntimeBuilder::new().initialize()?;
        run.report.frames = FrameCount(u64::MAX - 1);
        let error = run.run(FrameCount(2)).err().map(|error| error.code);
        assert_eq!(error, Some("runtime.tick_overflow"));
        assert_eq!(run.step()?.frames, FrameCount(u64::MAX));
        Ok(())
    }
}
