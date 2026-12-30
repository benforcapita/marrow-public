use std::any::{Any, TypeId, type_name};
use std::collections::{BTreeMap, btree_map::Entry};

use bevy_ecs::component::{Component, Mutable, StorageType};
use bevy_ecs::entity::Entity as BevyEntity;
use bevy_ecs::prelude::{Mut, World};

use super::system::{Arrived, announce, channel, unknown_export};
use crate::events::Stamped;
use crate::{Event, EventType, RuntimeError, SystemError, Tick};

/// The name of one entity. It lets an event say who it is for, and nothing more:
/// no one can use it to look inside the entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Entity(pub(crate) BevyEntity);

impl Entity {
    /// Stable wire representation for host-side inspection and control parameters.
    pub fn to_bits(self) -> u64 {
        self.0.to_bits()
    }

    /// Reconstructs an entity handle from its host wire representation, or
    /// returns `None` if the bit pattern is not a valid entity ID.
    ///
    /// Crate-private so bricks cannot fabricate entity handles; host callers
    /// decode wire IDs through [`crate::Runtime::entity_from_bits`].
    pub(crate) fn from_bits(bits: u64) -> Option<Self> {
        BevyEntity::try_from_bits(bits).map(Self)
    }
}

/// Plain value reported by host-only entity inspection ([D056]).
/// `Null` is an explicit absence, never a missing field.
#[derive(Clone, Debug, PartialEq)]
pub enum InspectValue {
    Bool(bool),
    I64(i64),
    U64(u64),
    F32(f32),
    String(String),
    Entity(Entity),
    Null,
}

/// Deterministic, read-only host snapshot of one living entity.
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySnapshot {
    pub id: Entity,
    pub kind: String,
    pub values: BTreeMap<String, InspectValue>,
}

/// An entity's own values, as the world stores them.
struct Body<V> {
    values: V,
    leaving: bool,
}

impl<V: Send + Sync + 'static> Component for Body<V> {
    const STORAGE_TYPE: StorageType = StorageType::Table;
    type Mutability = Mutable;
}

#[cfg(test)]
pub(crate) fn stored<V: Send + Sync + 'static>(world: &mut World) -> usize {
    world.query::<&Body<V>>().iter(world).count()
}

/// What an entity can do besides changing its own values.
pub struct Me<'a> {
    id: Entity,
    tick: Tick,
    leaving: &'a mut bool,
    out: &'a mut Outbox,
}

impl Me<'_> {
    pub fn id(&self) -> Entity {
        self.id
    }

    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// Announces an event. It arrives on the next tick.
    #[track_caller]
    pub fn send<E: Event>(&mut self, event: E) {
        self.out.push(event, std::panic::Location::caller());
    }

    /// Asks the runtime to remove this entity. It handles nothing more, and is
    /// gone before the next tick.
    pub fn leave(&mut self) {
        *self.leaving = true;
    }
}

/// What entities sent during their step.
#[derive(Default)]
pub(crate) struct Outbox {
    queues: BTreeMap<TypeId, Box<dyn Queue>>,
    /// The types that the entity that acts now is the first to send.
    unchecked: Vec<(EventType, &'static std::panic::Location<'static>)>,
    /// The event that stopped the step, because the game left out its brick.
    pub(super) refused: Option<RuntimeError>,
}

trait Queue: Send + Sync {
    fn events(&mut self) -> &mut dyn Any;
    fn post(&mut self, world: &mut World);
}

impl<E: Event> Queue for Vec<Stamped<E>> {
    fn events(&mut self) -> &mut dyn Any {
        self
    }

    fn post(&mut self, world: &mut World) {
        announce(world, self);
    }
}

impl Outbox {
    fn push<E: Event>(&mut self, event: E, at: &'static std::panic::Location<'static>) {
        let queue = match self.queues.entry(TypeId::of::<E>()) {
            Entry::Occupied(queue) => queue.into_mut(),
            Entry::Vacant(place) => {
                // A refused event ends the game, so its type is checked only once.
                self.unchecked.push((EventType::of::<E>(), at));
                place.insert(Box::new(Vec::<Stamped<E>>::new()))
            }
        };
        let Some(events) = queue.events().downcast_mut::<Vec<Stamped<E>>>() else {
            unreachable!("queues are keyed by the type they hold");
        };
        events.push((event, at));
    }

    /// Stops the step at the first event of a brick that the game left out.
    fn check(&mut self, world: &World, tick: Tick) -> Result<(), SystemError> {
        let mut sent = self.unchecked.drain(..);
        self.refused = sent
            .find_map(|(event, at)| unknown_export(world, event, at, "entity.unknown_event", tick));
        match self
            .refused
            .as_ref()
            .and_then(|error| error.cause.as_deref())
        {
            Some(cause) => Err(cause.clone()),
            None => Ok(()),
        }
    }

    pub fn post(&mut self, world: &mut World) {
        self.queues.values_mut().for_each(|queue| queue.post(world));
    }
}

type Reaction =
    dyn Fn(&mut World, &[BevyEntity], Tick, &mut Outbox) -> Result<(), SystemError> + Send + Sync;
type Maker<V> = dyn Fn(&mut World) -> Vec<V> + Send + Sync;
type Inspector<V> = fn(&V) -> BTreeMap<String, InspectValue>;

/// One kind of entity: the values each one holds and how it reacts to events.
///
/// Only a game defines kinds, and only the runtime creates entities from them.
/// An entity changes nothing but its own values, and those values are the only
/// memory in a game. A reaction can hold nothing but fixed `Copy` constants.
///
/// ```
/// use eng_core::{Entity, FrameCount, RuntimeBuilder, Tick, Writer, event};
///
/// event!(Hit for enemy { enemy: Entity });
/// event!(Fell {});
///
/// struct Enemy { health: i64 }
///
/// let mut game = RuntimeBuilder::new();
/// game.entity("enemy", |enemy| {
///     enemy.at_start(Enemy { health: 1 });
///     enemy.on(|enemy: &mut Enemy, _: &Hit, me| {
///         enemy.health -= 1;
///         if enemy.health == 0 {
///             me.send(Fell {});
///         }
///         Ok(())
///     });
/// });
/// game.initialize()?.run(FrameCount(3))?;
/// # Ok::<(), eng_core::RuntimeError>(())
/// ```
///
/// State kept beside an entity instead of inside it does not compile:
///
/// ```compile_fail,E0277
/// use eng_core::{RuntimeBuilder, event};
/// use std::sync::atomic::{AtomicU64, Ordering};
/// event!(Hit {});
/// struct Enemy;
/// RuntimeBuilder::new().entity("enemy", |enemy| {
///     let hits = AtomicU64::new(0);
///     enemy.on(move |_: &mut Enemy, _: &Hit, _| {
///         hits.fetch_add(1, Ordering::Relaxed);
///         Ok(())
///     });
/// });
/// ```
///
/// An event cannot be changed, not even by the entity it is for:
///
/// ```compile_fail,E0594
/// use eng_core::{RuntimeBuilder, event};
/// event!(Hit { damage: i64 });
/// struct Enemy;
/// RuntimeBuilder::new().entity("enemy", |enemy| {
///     enemy.on(|_: &mut Enemy, hit: &Hit, _| {
///         hit.damage = 0;
///         Ok(())
///     });
/// });
/// ```
pub struct Kind<V> {
    name: String,
    uses: Vec<String>,
    events: Vec<EventType>,
    start: Vec<V>,
    makers: Vec<Box<Maker<V>>>,
    reactions: Vec<Box<Reaction>>,
    /// Run after every reaction, so an entity speaks of its newest values.
    speeches: Vec<Box<Reaction>>,
    inspector: Option<Inspector<V>>,
    /// In the order they were created.
    living: Vec<BevyEntity>,
}

impl<V: Send + Sync + 'static> Kind<V> {
    pub(crate) fn new(name: String) -> Self {
        Self {
            name,
            uses: Vec::new(),
            events: Vec::new(),
            start: Vec::new(),
            makers: Vec::new(),
            reactions: Vec::new(),
            speeches: Vec::new(),
            inspector: None,
            living: Vec::new(),
        }
    }

    /// Registers a pure, host-only read projection for `Runtime::inspect` ([D056]).
    /// Never reachable from brick systems or entity reactions.
    pub fn inspect_with(&mut self, read: fn(&V) -> BTreeMap<String, InspectValue>) -> &mut Self {
        self.inspector = Some(read);
        self
    }

    /// Names a brick whose events this kind relies on. The game does not start
    /// without that brick.
    pub fn uses(&mut self, brick: impl Into<String>) -> &mut Self {
        self.uses.push(brick.into());
        self
    }

    /// Has the runtime create one with these values when the game starts.
    pub fn at_start(&mut self, values: V) -> &mut Self {
        self.start.push(values);
        self
    }

    /// Has the runtime create one for every such event. The new entity handles
    /// events from the next tick.
    pub fn create_on<E: Event>(
        &mut self,
        make: impl Fn(&E) -> V + Copy + Send + Sync + 'static,
    ) -> &mut Self {
        self.events.push(EventType::of::<E>());
        self.makers.push(Box::new(move |world| {
            channel::<E>(world);
            let arrived = world.resource::<Arrived<E>>();
            arrived.this_tick().iter().map(&make).collect()
        }));
        self
    }

    /// Subscribes to an event. The entity gets the event to read and its own
    /// values to change, after the bricks have run. Reactions run in the order
    /// they are listed, each with its events in the order they were sent. Every
    /// entity of this kind handles one event, oldest entity first, before the next.
    pub fn on<E: Event>(
        &mut self,
        react: impl Fn(&mut V, &E, &mut Me) -> Result<(), SystemError> + Copy + Send + Sync + 'static,
    ) -> &mut Self {
        self.events.push(EventType::of::<E>());
        self.reactions
            .push(Box::new(move |world, living, tick, out| {
                channel::<E>(world);
                world.resource_scope(|world, arrived: Mut<Arrived<E>>| {
                    let mut tell = |id: BevyEntity, event: &E| {
                        with_body(world, id, tick, out, |values: &mut V, me| {
                            react(values, event, me)
                        })
                    };
                    for event in arrived.this_tick() {
                        match event.target() {
                            Some(Entity(id)) => tell(id, event)?,
                            None => living.iter().try_for_each(|id| tell(*id, event))?,
                        }
                    }
                    Ok(())
                })
            }));
        self
    }

    /// Lets the entity speak once in every tick, even when no event reached it.
    /// It runs after all reactions, wherever it is listed, and starts on the tick
    /// after the entity appears. It can read the entity's values and send events:
    ///
    /// ```
    /// use eng_core::{FrameCount, RuntimeBuilder, event};
    /// event!(Here { x: i64 });
    /// struct Hero { x: i64 }
    /// let mut game = RuntimeBuilder::new();
    /// game.entity("hero", |hero| {
    ///     hero.at_start(Hero { x: 3 }).every_tick(|hero: &Hero, me| {
    ///         me.send(Here { x: hero.x });
    ///         Ok(())
    ///     });
    /// });
    /// game.initialize()?.run(FrameCount(2))?;
    /// # Ok::<(), eng_core::RuntimeError>(())
    /// ```
    ///
    /// Only an event changes a value, so this does not compile:
    ///
    /// ```compile_fail,E0594
    /// use eng_core::RuntimeBuilder;
    /// struct Hero { x: i64 }
    /// RuntimeBuilder::new().entity("hero", |hero| {
    ///     hero.every_tick(|hero: &Hero, _| {
    ///         hero.x += 1;
    ///         Ok(())
    ///     });
    /// });
    /// ```
    ///
    /// Nor does state kept beside the entity:
    ///
    /// ```compile_fail,E0277
    /// use eng_core::RuntimeBuilder;
    /// use std::sync::atomic::{AtomicU64, Ordering};
    /// struct Hero;
    /// RuntimeBuilder::new().entity("hero", |hero| {
    ///     let ticks = AtomicU64::new(0);
    ///     hero.every_tick(move |_: &Hero, _| {
    ///         ticks.fetch_add(1, Ordering::Relaxed);
    ///         Ok(())
    ///     });
    /// });
    /// ```
    pub fn every_tick(
        &mut self,
        speak: impl Fn(&V, &mut Me) -> Result<(), SystemError> + Copy + Send + Sync + 'static,
    ) -> &mut Self {
        self.speeches
            .push(Box::new(move |world, living, tick, out| {
                living.iter().try_for_each(|id| {
                    with_body(world, *id, tick, out, |values: &mut V, me| {
                        speak(values, me)
                    })
                })
            }));
        self
    }

    fn create(&mut self, world: &mut World, values: Vec<V>) {
        let leaving = false;
        let bodies = values.into_iter().map(|values| Body { values, leaving });
        self.living
            .extend(bodies.map(|body| world.spawn(body).id()));
    }

    /// Attaches values to an entity a startup plan pre-allocated. The caller
    /// guarantees the entity exists and has no body yet.
    fn attach(&mut self, world: &mut World, id: BevyEntity, values: V) {
        if let Ok(mut entity) = world.get_entity_mut(id) {
            entity.insert(Body {
                values,
                leaving: false,
            });
            self.living.push(id);
        }
    }
}

/// Hands an entity its own values, unless it is leaving or already gone.
fn with_body<V: Send + Sync + 'static>(
    world: &mut World,
    id: BevyEntity,
    tick: Tick,
    out: &mut Outbox,
    act: impl FnOnce(&mut V, &mut Me) -> Result<(), SystemError>,
) -> Result<(), SystemError> {
    let Some(mut body) = world.get_mut::<Body<V>>(id) else {
        return Ok(());
    };
    let Body { values, leaving } = &mut *body;
    if *leaving {
        return Ok(());
    }
    let id = Entity(id);
    let acted = act(
        values,
        &mut Me {
            id,
            tick,
            leaving,
            out,
        },
    );
    out.check(world, tick)?;
    acted
}

/// A kind with its values hidden, so the runtime can hold every kind.
pub(crate) trait AnyKind: Send + Sync {
    fn name(&self) -> &str;
    fn uses(&self) -> &[String];
    /// Every event it subscribes to.
    fn events(&self) -> &[EventType];
    /// Identifies the values. Two kinds may not share them.
    fn values(&self) -> (TypeId, &'static str);
    fn start(&mut self, world: &mut World);
    /// Drops queued `at_start` values without spawning them. A restored world
    /// already carries them in its file, so the registrations must not stay
    /// allocated for the runtime's lifetime.
    fn discard_start(&mut self);
    fn react(&self, world: &mut World, tick: Tick, out: &mut Outbox) -> Result<(), SystemError>;
    /// Removes entities that left, then creates new ones.
    fn renew(&mut self, world: &mut World);
    /// Attaches startup-plan values to a pre-allocated entity of this kind.
    fn attach_prepared(&mut self, world: &mut World, id: BevyEntity, values: Box<dyn Any>);
    /// Appends host-only snapshots for every living entity of this kind.
    fn inspect(&self, world: &World, out: &mut Vec<EntitySnapshot>);
}

impl<V: Send + Sync + 'static> AnyKind for Kind<V> {
    fn name(&self) -> &str {
        &self.name
    }

    fn uses(&self) -> &[String] {
        &self.uses
    }

    fn events(&self) -> &[EventType] {
        &self.events
    }

    fn values(&self) -> (TypeId, &'static str) {
        (TypeId::of::<V>(), type_name::<V>())
    }

    fn start(&mut self, world: &mut World) {
        let values = std::mem::take(&mut self.start);
        self.create(world, values);
    }

    fn discard_start(&mut self) {
        self.start.clear();
    }

    fn react(&self, world: &mut World, tick: Tick, out: &mut Outbox) -> Result<(), SystemError> {
        let mut acts = self.reactions.iter().chain(&self.speeches);
        acts.try_for_each(|react| react(world, &self.living, tick, out))
    }

    fn renew(&mut self, world: &mut World) {
        self.living.retain(|id| {
            let stays = world.get::<Body<V>>(*id).is_some_and(|body| !body.leaving);
            if !stays {
                world.despawn(*id);
            }
            stays
        });
        let made: Vec<_> = self.makers.iter().flat_map(|make| make(world)).collect();
        self.create(world, made);
    }

    fn attach_prepared(&mut self, world: &mut World, id: BevyEntity, values: Box<dyn Any>) {
        let Ok(values) = values.downcast::<V>() else {
            unreachable!("spawn_prepared matches kinds by TypeId, so the box always matches");
        };
        self.attach(world, id, *values);
    }

    fn inspect(&self, world: &World, out: &mut Vec<EntitySnapshot>) {
        for &id in &self.living {
            let Some(body) = world.get::<Body<V>>(id) else {
                continue;
            };
            let values = self
                .inspector
                .map(|read| read(&body.values))
                .unwrap_or_default();
            out.push(EntitySnapshot {
                id: Entity(id),
                kind: self.name.clone(),
                values,
            });
        }
    }
}
