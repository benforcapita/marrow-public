pub(crate) mod entity;
pub(crate) mod startup;
pub(crate) mod system;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use bevy_ecs::component::ComponentId;
use bevy_ecs::prelude::{IntoScheduleConfigs, Resource, Schedule, SystemSet, World};
use bevy_ecs::schedule::{
    LogLevel, ScheduleBuildError, ScheduleBuildSettings, ScheduleBuildWarning,
    SingleThreadedExecutor,
};

use crate::schedule::Plan;
use crate::{Event, EventType, RuntimeError, Slot, Tick};
use entity::{AnyKind, Outbox};
use system::Target;

#[derive(Resource)]
pub(crate) struct Now(Tick);

#[derive(Resource, Default)]
pub(crate) struct Failure(OnceLock<RuntimeError>);

/// What to call each conflict in an error. Bevy drops names in release builds.
#[derive(Resource, Default)]
pub(crate) struct Names(BTreeMap<ComponentId, String>);

fn describe(world: &World, ids: &[ComponentId]) -> String {
    let names = world.resource::<Names>();
    let known = ids.iter().filter_map(|id| names.0.get(id).cloned());
    known.collect::<Vec<_>>().join(", ")
}

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct Order(usize);

fn schedule(
    world: &mut World,
    slot: Slot,
    systems: Plan,
    settings: ScheduleBuildSettings,
) -> Result<Schedule, RuntimeError> {
    let mut schedule = Schedule::default();
    let names: Vec<_> = systems.iter().map(|system| system.name.clone()).collect();
    for (index, system) in systems.into_iter().enumerate() {
        let target = Target {
            schedule: &mut schedule,
            slot,
            index,
            after: system.after,
            name: system.name,
        };
        system
            .install
            .run(world, target)
            .map_err(|shared| RuntimeError {
                slot: Some(slot),
                system: Some(names[index].clone()),
                ..RuntimeError::new(
                    "ecs.conflicting_access",
                    format!("{} asks for {shared} twice.", names[index]),
                    "Ask for it once.",
                )
            })?;
    }
    schedule.set_executor(SingleThreadedExecutor::new());
    schedule.set_build_settings(ScheduleBuildSettings {
        ambiguity_detection: LogLevel::Error,
        ..settings
    });
    let keys: Vec<_> = schedule
        .graph()
        .systems
        .iter()
        .map(|(key, ..)| key)
        .collect();
    let name = |key| {
        let index = keys.iter().position(|other| *other == key);
        index.map_or("a system", |index| names[index].as_str())
    };
    schedule.initialize(world).map_err(|error| {
        let (message, hint) = match &error {
            ScheduleBuildError::Elevated(ScheduleBuildWarning::Ambiguity(pairs)) => {
                let pairs = pairs.0.0.iter().map(|(a, b, shared)| {
                    let mut pair = [name(*a), name(*b)];
                    pair.sort_unstable();
                    format!(
                        "{} and {} both use {} but have no order.",
                        pair[0],
                        pair[1],
                        describe(world, shared)
                    )
                });
                (
                    pairs.collect::<Vec<_>>().join(" "),
                    "Call after() or after_brick() on the one that must run second.",
                )
            }
            _ => (
                format!("{error:?}"),
                "Report this: the kernel built an invalid schedule.",
            ),
        };
        RuntimeError {
            slot: Some(slot),
            ..RuntimeError::new("ecs.ambiguous_order", message, hint)
        }
    })?;
    // Every conflict has an order. Only now fix the rest, so that the tie-break
    // by name can never hide a missing one.
    for index in 1..names.len() {
        schedule.configure_sets(Order(index).after(Order(index - 1)));
    }
    Ok(schedule)
}

pub(crate) struct Runner {
    world: World,
    tick: [Schedule; 3],
    draw: Schedule,
    kinds: Vec<Box<dyn AnyKind>>,
    out: Outbox,
}

fn execute(world: &mut World, schedule: &mut Schedule) -> Result<(), RuntimeError> {
    schedule.run(world);
    world.resource_mut::<Failure>().0.take().map_or(Ok(()), Err)
}

impl Runner {
    pub fn send_input<E: Event>(&mut self, event: E, at: &'static std::panic::Location<'static>) {
        system::send_input(&mut self.world, event, at);
    }

    pub fn start(
        plans: [Plan; 5],
        kinds: Vec<Box<dyn AnyKind>>,
        exports: Option<BTreeSet<EventType>>,
        startup_plan: Option<startup::StartupPlan>,
    ) -> Result<Self, RuntimeError> {
        Self::build(
            plans,
            kinds,
            exports,
            startup_plan,
            ScheduleBuildSettings::default(),
        )
    }

    fn build(
        plans: [Plan; 5],
        mut kinds: Vec<Box<dyn AnyKind>>,
        exports: Option<BTreeSet<EventType>>,
        startup_plan: Option<startup::StartupPlan>,
        settings: ScheduleBuildSettings,
    ) -> Result<Self, RuntimeError> {
        let mut world = World::new();
        world.insert_resource(Now(Tick(0)));
        world.init_resource::<Failure>();
        world.init_resource::<Names>();
        if let Some(exports) = exports {
            world.insert_resource(system::Exports(exports));
        }
        let [startup, prepare, simulate, react, draw] = plans;
        let mut build = |slot, plan| schedule(&mut world, slot, plan, settings.clone());
        let mut startup = build(Slot::Startup, startup)?;
        let tick = [
            build(Slot::Prepare, prepare)?,
            build(Slot::Simulate, simulate)?,
            build(Slot::React, react)?,
        ];
        let draw = build(Slot::Draw, draw)?;
        // A plan restoring a saved world replays nothing: the file already
        // carries the at_start entities and everything brick startup systems
        // generated, so running either again would duplicate the world.
        let restores = startup_plan
            .as_ref()
            .is_some_and(startup::StartupPlan::restores_world);
        if !restores {
            execute(&mut world, &mut startup)?;
            kinds.iter_mut().for_each(|kind| kind.start(&mut world));
        } else {
            kinds.iter_mut().for_each(|kind| kind.discard_start());
        }
        // On error the unstarted world drops with the failed build.
        if let Some(plan) = startup_plan {
            plan.execute(&mut world, &mut kinds)?;
        }
        Ok(Self {
            world,
            tick,
            draw,
            kinds,
            out: Outbox::default(),
        })
    }

    pub fn step(&mut self, tick: Tick) -> Result<(), RuntimeError> {
        self.world.resource_mut::<Now>().0 = tick;
        system::deliver_events(&mut self.world);
        for phase in &mut self.tick {
            execute(&mut self.world, phase)?;
        }
        self.step_entities(tick)
    }

    /// Bricks are done. Every entity now handles what arrived this tick and
    /// changes itself, then the runtime removes and creates entities.
    fn step_entities(&mut self, tick: Tick) -> Result<(), RuntimeError> {
        for kind in &self.kinds {
            kind.react(&mut self.world, tick, &mut self.out)
                .map_err(|cause| {
                    let failed = RuntimeError::from_entity(kind.name(), tick, cause);
                    match self.out.refused.take() {
                        Some(refused) => RuntimeError {
                            system: failed.system,
                            ..refused
                        },
                        None => failed,
                    }
                })?;
        }
        for kind in &mut self.kinds {
            kind.renew(&mut self.world);
        }
        self.out.post(&mut self.world);
        Ok(())
    }

    pub fn draw(&mut self) -> Result<(), RuntimeError> {
        system::exchange_events(&mut self.world);
        let drawn = execute(&mut self.world, &mut self.draw);
        system::exchange_events(&mut self.world);
        drawn
    }

    pub fn inspect(&self) -> Vec<entity::EntitySnapshot> {
        let mut out = Vec::new();
        for kind in &self.kinds {
            kind.inspect(&self.world, &mut out);
        }
        out
    }

    pub fn kind_names(&self) -> Vec<String> {
        self.kinds
            .iter()
            .map(|kind| kind.name().to_owned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::{Mutex, PoisonError};

    use super::entity::Kind;
    use super::*;
    use crate::schedule::plan;
    use crate::{Reader, Registration, System, Writer, event};

    event!(Number { value: u64 });
    event!(Total { value: u64 });

    fn system<M>(name: &str, system: impl System<M>) -> Registration {
        let install = system::install(system);
        Registration::new(Slot::Simulate, "test".into(), name.into(), install)
    }

    /// Two ordered senders, an entity that adds up what they send, and a reader
    /// of what the entity announces. Registers the systems forwards or backwards.
    fn trace(reversed: bool, shuffle_seed: Option<u64>) -> Result<Vec<u64>, RuntimeError> {
        // Leaked so systems can write to it from outside the game's own state.
        let seen: &Mutex<Vec<u64>> = Box::leak(Box::default());
        let one = system("one", |tick: Tick, mut out: Writer<Number>| {
            out.send(Number { value: tick.0 });
            Ok(())
        });
        let mut two = system("two", |tick: Tick, mut out: Writer<Number>| {
            out.send(Number { value: tick.0 * 10 });
            Ok(())
        });
        two.after("one");
        let read = system("read", move |totals: Reader<Total>| {
            let mut log = seen.lock().unwrap_or_else(PoisonError::into_inner);
            log.extend(totals.read().iter().map(|total| total.value));
            Ok(())
        });
        let mut systems = vec![one, two, read];
        if reversed {
            systems.reverse();
        }
        let mut adder = Kind::<u64>::new("adder".into());
        adder.at_start(0).on(|sum: &mut u64, number: &Number, me| {
            // Not commutative, so a changed order changes the total.
            *sum = (*sum * 3 + number.value) % 1_000_003;
            me.send(Total { value: *sum });
            Ok(())
        });
        let settings = ScheduleBuildSettings {
            shuffle_seed,
            ..Default::default()
        };
        let plans = plan(systems, &BTreeSet::default())?;
        let mut runner = Runner::build(plans, vec![Box::new(adder)], None, None, settings)?;
        for tick in 1..=60 {
            runner.step(Tick(tick))?;
        }
        let seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(seen.clone())
    }

    #[test]
    fn events_do_not_pile_up_with_or_without_drawing() -> Result<(), RuntimeError> {
        for draws in [false, true] {
            let send = system("send", |tick: Tick, mut out: Writer<Number>| {
                out.send(Number { value: tick.0 });
                Ok(())
            });
            let plans = plan(vec![send], &BTreeSet::default())?;
            let mut runner = Runner::start(plans, Vec::new(), None, None)?;
            for tick in 1..=100 {
                runner.step(Tick(tick))?;
                if draws && tick % 3 == 0 {
                    runner.draw()?;
                }
                assert!(system::kept::<Number>(&runner.world) <= 1);
            }
        }
        Ok(())
    }

    #[test]
    fn an_entity_that_left_is_not_kept() -> Result<(), RuntimeError> {
        let send = system("send", |mut out: Writer<Number>| {
            out.send(Number { value: 1 });
            Ok(())
        });
        let mut brief = Kind::<u64>::new("brief".into());
        brief.create_on(|number: &Number| number.value);
        brief.on(|_: &mut u64, _: &Number, me| {
            me.leave();
            Ok(())
        });
        let plans = plan(vec![send], &BTreeSet::default())?;
        let mut runner = Runner::start(plans, vec![Box::new(brief)], None, None)?;
        for tick in 1..=50 {
            runner.step(Tick(tick))?;
        }
        assert_eq!(entity::stored::<u64>(&mut runner.world), 1);
        Ok(())
    }

    #[test]
    fn registration_order_and_shuffling_never_change_the_result() -> Result<(), RuntimeError> {
        let expected = trace(false, None)?;
        assert_eq!(expected.len(), 116);
        assert_eq!(expected[..4], [1, 13, 41, 143]);
        assert_eq!(trace(true, None)?, expected);
        for seed in 0..20 {
            assert_eq!(trace(seed % 2 == 0, Some(seed))?, expected);
        }
        Ok(())
    }
}
