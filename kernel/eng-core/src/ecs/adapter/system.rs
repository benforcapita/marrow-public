use std::any::type_name;
use std::mem::{swap, take};

use bevy_ecs::prelude::{IntoScheduleConfigs, Res, ResMut, Resource, World};
use bevy_ecs::query::FilteredAccessSet;
use bevy_ecs::schedule::Schedule;
use bevy_ecs::system::{StaticSystemParam, SystemParam, SystemParamItem};

use super::{Failure, Names, Now, Order};
use crate::{Event, EventType, Reader, RuntimeError, Slot, SystemError, Tick, Writer};

/// Events of one type that systems read now: those that arrived for the tick,
/// or during a drawing those that the latest tick sent. Nothing older is kept.
#[derive(Resource)]
pub(crate) struct Arrived<T: Send + Sync + 'static> {
    events: Vec<T>,
}

impl<T: Send + Sync + 'static> Arrived<T> {
    pub fn this_tick(&self) -> &[T] {
        &self.events
    }
}

#[derive(Resource)]
pub(crate) struct Sent<T: Send + Sync + 'static>(Vec<T>);

/// Every event the game's bricks export. Absent in kernel-only games, which
/// are unchecked: nothing can be unknown without a list to check against.
#[derive(Resource)]
pub(crate) struct Exports(pub(crate) std::collections::BTreeSet<EventType>);

/// Sending an exported event whose brick the game did not select. `None` when
/// the event is a game's own, when no export list exists, or when it is listed.
pub(crate) fn unknown_export(
    world: &World,
    event: EventType,
    at: &'static std::panic::Location<'static>,
    code: &'static str,
    tick: Tick,
) -> Option<RuntimeError> {
    if !event.exported() || world.get_resource::<Exports>()?.0.contains(&event) {
        return None;
    }
    let message = format!(
        "{} is an event of a brick this game did not select.",
        event.name()
    );
    let hint = "Select its brick in game.toml, or use an event of a brick you selected.";
    let cause = SystemError {
        code,
        message: message.clone(),
        hint,
        location: Some((at.file(), at.line())),
    };
    Some(RuntimeError {
        tick: Some(tick),
        cause: Some(Box::new(cause)),
        ..RuntimeError::new(code, message, hint)
    })
}

/// What to do with the events of one type, without knowing it.
struct Channel {
    exchange: fn(&mut World),
    forget_sent: fn(&mut World),
}

#[derive(Resource, Default)]
struct Channels(Vec<Channel>);

pub(crate) fn channel<T: Send + Sync + 'static>(world: &mut World) {
    if world.contains_resource::<Sent<T>>() {
        return;
    }
    world.insert_resource(Arrived::<T> { events: Vec::new() });
    world.insert_resource(Sent::<T>(Vec::new()));
    let id = world.register_component::<Sent<T>>();
    let mut names = world.get_resource_or_init::<Names>();
    names.0.insert(id, format!("event {}", type_name::<T>()));
    world.get_resource_or_init::<Channels>().0.push(Channel {
        exchange: exchange::<T>,
        forget_sent: |world| world.resource_mut::<Sent<T>>().0.clear(),
    });
}

/// Sends what entities announced, after everything the bricks sent.
pub(crate) fn announce<T: Event>(world: &mut World, events: &mut Vec<T>) {
    channel::<T>(world);
    world.resource_mut::<Sent<T>>().0.append(events);
}

pub(super) fn send_input<T: Event>(
    world: &mut World,
    event: T,
    at: &'static std::panic::Location<'static>,
) {
    if let Some(error) = unknown_export(
        world,
        EventType::of::<T>(),
        at,
        "input.unknown_event",
        Tick(world.resource::<Now>().0.0 + 1),
    ) {
        let _ = world.resource_mut::<Failure>().0.set(error);
        return;
    }
    channel::<T>(world);
    world.resource_mut::<Sent<T>>().0.push(event);
}

fn exchange<T: Send + Sync + 'static>(world: &mut World) {
    let mut events = take(&mut world.resource_mut::<Sent<T>>().0);
    swap(&mut events, &mut world.resource_mut::<Arrived<T>>().events);
    world.resource_mut::<Sent<T>>().0 = events;
}

fn for_each_channel(world: &mut World, act: impl Fn(&Channel, &mut World)) {
    let channels = take(&mut world.get_resource_or_init::<Channels>().0);
    channels.iter().for_each(|channel| act(channel, world));
    world.resource_mut::<Channels>().0 = channels;
}

/// Hands everything sent in the last tick to this one.
pub(crate) fn deliver_events(world: &mut World) {
    for_each_channel(world, |channel, world| {
        (channel.exchange)(world);
        (channel.forget_sent)(world);
    });
}

/// Lets systems read what was sent and not delivered yet. A second call undoes it.
pub(crate) fn exchange_events(world: &mut World) {
    for_each_channel(world, |channel, world| (channel.exchange)(world));
}

#[cfg(test)]
pub(crate) fn kept<T: Send + Sync + 'static>(world: &World) -> usize {
    world.resource::<Arrived<T>>().events.len()
}

pub(crate) trait ParamBackend {
    type Backend: SystemParam + 'static;
    type Item<'w, 's>;
    fn item<'w, 's>(item: SystemParamItem<'w, 's, Self::Backend>) -> Self::Item<'w, 's>;
    /// Notes which events the parameter receives and sends.
    fn events(_receives: &mut Vec<EventType>, _sends: &mut Vec<EventType>) {}
    /// Prepares the world and records what the parameter touches. Bevy panics
    /// on a conflict inside one system, so find it here first.
    fn access(world: &mut World, access: &mut FilteredAccessSet) -> Result<(), String>;
}

/// Something a system can ask for: `Tick`, `Reader` or `Writer`. Entities are not
/// on the list, because a brick never touches one.
#[expect(private_bounds, reason = "Keeps Bevy out of the public API.")]
pub trait Param: ParamBackend {}
impl<T: ParamBackend> Param for T {}

/// A parameter that only looks.
#[diagnostic::on_unimplemented(
    message = "a draw system can only look",
    note = "ask for `Reader` or `Tick`"
)]
pub(crate) trait Look: ParamBackend {}
impl Look for Tick {}
impl<T: Event> Look for Reader<'_, T> {}

fn write<R: Resource>(world: &mut World, access: &mut FilteredAccessSet) -> Result<(), String> {
    let id = world.register_component::<R>();
    let mut own = FilteredAccessSet::default();
    own.add_resource_write(id);
    if !access.is_compatible(&own) {
        return Err(super::describe(world, &[id]));
    }
    access.extend(own);
    Ok(())
}

impl ParamBackend for Tick {
    type Backend = Res<'static, Now>;
    type Item<'w, 's> = Tick;
    fn item<'w, 's>(item: SystemParamItem<'w, 's, Self::Backend>) -> Self::Item<'w, 's> {
        item.0
    }
    fn access(_: &mut World, _: &mut FilteredAccessSet) -> Result<(), String> {
        Ok(())
    }
}

impl<T: Event> ParamBackend for Reader<'_, T> {
    type Backend = Res<'static, Arrived<T>>;
    type Item<'w, 's> = Reader<'w, T>;
    fn item<'w, 's>(item: SystemParamItem<'w, 's, Self::Backend>) -> Self::Item<'w, 's> {
        Reader(item.into_inner().this_tick())
    }
    fn events(receives: &mut Vec<EventType>, _: &mut Vec<EventType>) {
        receives.push(EventType::of::<T>());
    }
    fn access(world: &mut World, _: &mut FilteredAccessSet) -> Result<(), String> {
        channel::<T>(world);
        Ok(())
    }
}

impl<T: Event> ParamBackend for Writer<'_, T> {
    type Backend = ResMut<'static, Sent<T>>;
    type Item<'w, 's> = Writer<'w, T>;
    fn item<'w, 's>(item: SystemParamItem<'w, 's, Self::Backend>) -> Self::Item<'w, 's> {
        Writer(&mut item.into_inner().0)
    }
    fn events(_: &mut Vec<EventType>, sends: &mut Vec<EventType>) {
        sends.push(EventType::of::<T>());
    }
    fn access(world: &mut World, access: &mut FilteredAccessSet) -> Result<(), String> {
        channel::<T>(world);
        write::<Sent<T>>(world, access)
    }
}

type InstallFn = dyn FnOnce(&mut World, Target<'_>) -> Result<(), String>;

/// Adds one system to a schedule. An error names what the system asked for twice.
pub(crate) struct Install {
    run: Box<InstallFn>,
    pub receives: Vec<EventType>,
    pub sends: Vec<EventType>,
}

pub(crate) struct Target<'a> {
    pub schedule: &'a mut Schedule,
    pub slot: Slot,
    pub index: usize,
    pub after: Vec<usize>,
    pub name: String,
}

impl Install {
    pub fn run(self, world: &mut World, target: Target<'_>) -> Result<(), String> {
        (self.run)(world, target)
    }
}

pub(crate) trait SystemBackend<Marker>: Send + Sync + 'static {
    type Params: Param;
    fn call(&self, params: <Self::Params as ParamBackend>::Item<'_, '_>)
    -> Result<(), SystemError>;
}

/// A function or closure whose parameters state everything it touches.
#[diagnostic::on_unimplemented(
    message = "a brick's system can only ask for `Tick`, `Reader` and `Writer`, and can hold only fixed `Copy` constants",
    note = "a brick never touches an entity: send an event, and let the entity subscribe with `Kind::on`",
    note = "a brick has no memory: keep counters, lists and other state in an entity's own values"
)]
#[expect(private_bounds, reason = "Keeps Bevy out of the public API.")]
pub trait System<Marker>: SystemBackend<Marker> {}
impl<Marker, T: SystemBackend<Marker>> System<Marker> for T {}

/// A system that only looks, for drawing.
#[expect(private_bounds, reason = "Keeps Bevy out of the public API.")]
pub trait ReadSystem<Marker>: System<Marker> + ReadOnly<Marker> {}
impl<Marker, T: System<Marker> + ReadOnly<Marker>> ReadSystem<Marker> for T {}

pub(crate) trait ReadOnly<Marker>: SystemBackend<Marker, Params: Look> {}
impl<Marker, T: SystemBackend<Marker, Params: Look>> ReadOnly<Marker> for T {}

pub(crate) fn install<M, S: System<M>>(system: S) -> Install {
    let (mut receives, mut sends) = (Vec::new(), Vec::new());
    S::Params::events(&mut receives, &mut sends);
    let run = Box::new(move |world: &mut World, target: Target<'_>| {
        S::Params::access(world, &mut FilteredAccessSet::default())?;
        let Target {
            schedule,
            slot,
            index,
            after,
            name,
        } = target;
        let run = move |params: StaticSystemParam<<S::Params as ParamBackend>::Backend>,
                        failure: Res<Failure>,
                        now: Res<Now>| {
            if failure.0.get().is_none()
                && let Err(cause) = system.call(S::Params::item(params.into_inner()))
            {
                let _ = failure
                    .0
                    .set(RuntimeError::from_system(slot, &name, now.0, cause));
            }
        };
        let mut configured = run.in_set(Order(index));
        for earlier in after {
            configured = configured.after(Order(earlier));
        }
        schedule.add_systems(configured);
        Ok(())
    });
    Install {
        run,
        receives,
        sends,
    }
}

macro_rules! systems {
    ($($name:ident),*) => {
        #[allow(non_snake_case, unused_variables, clippy::unused_unit, reason = "Type names double as variables, and the empty list uses none.")]
        impl<$($name: ParamBackend),*> ParamBackend for ($($name,)*) {
            type Backend = ($($name::Backend,)*);
            type Item<'w, 's> = ($($name::Item<'w, 's>,)*);
            fn item<'w, 's>(
                ($($name,)*): SystemParamItem<'w, 's, Self::Backend>,
            ) -> Self::Item<'w, 's> {
                ($($name::item($name),)*)
            }
            fn events(receives: &mut Vec<EventType>, sends: &mut Vec<EventType>) {
                $($name::events(receives, sends);)*
            }
            fn access(world: &mut World, access: &mut FilteredAccessSet) -> Result<(), String> {
                $($name::access(world, access)?;)*
                Ok(())
            }
        }

        impl<$($name: Look),*> Look for ($($name,)*) {}

        #[allow(non_snake_case, reason = "Type names double as variables, and the empty list uses none.")]
        impl<Func, $($name: ParamBackend),*> SystemBackend<fn($($name,)*)> for Func
        where
            Func: Copy + Send + Sync + 'static,
            for<'a> &'a Func: Fn($($name),*) -> Result<(), SystemError>
                + Fn($($name::Item<'_, '_>),*) -> Result<(), SystemError>,
        {
            type Params = ($($name,)*);
            fn call(
                &self,
                ($($name,)*): <Self::Params as ParamBackend>::Item<'_, '_>,
            ) -> Result<(), SystemError> {
                fn inner<$($name),*>(
                    run: impl Fn($($name),*) -> Result<(), SystemError>,
                    $($name: $name),*
                ) -> Result<(), SystemError> {
                    run($($name),*)
                }
                inner(self, $($name),*)
            }
        }
    };
}

systems!();
systems!(A);
systems!(A, B);
systems!(A, B, C);
systems!(A, B, C, D);
systems!(A, B, C, D, E);
systems!(A, B, C, D, E, F);
