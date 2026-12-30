use std::collections::BTreeMap;

use bevy_ecs::entity::Entity as BevyEntity;
use bevy_ecs::prelude::World;

use super::entity::{AnyKind, Entity};
use crate::RuntimeError;

/// Host-only lookup from a startup plan's logical IDs to the entities it
/// pre-allocated. Phase 2 resolves references through it before constructing.
pub struct EntityResolver {
    map: BTreeMap<String, Entity>,
}

impl EntityResolver {
    /// The pre-allocated entity for a logical ID, if phase 1 allocated it.
    pub fn resolve(&self, logical_id: &str) -> Option<Entity> {
        self.map.get(logical_id).copied()
    }

    /// Every logical ID and its entity, in sorted logical-ID order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Entity)> {
        self.map.iter().map(|(id, entity)| (id.as_str(), *entity))
    }
}

/// Host-only access to the world while a startup plan runs. Never reachable
/// from brick systems or entity reactions:
///
/// ```compile_fail,E0277
/// use eng_core::RuntimeBuilder;
/// RuntimeBuilder::new().import("bad", |brick| {
///     brick.simulate("peek", |_: &mut eng_core::StartupContext| Ok(()));
/// });
/// ```
///
/// ```compile_fail,E0277
/// use eng_core::RuntimeBuilder;
/// RuntimeBuilder::new().import("bad", |brick| {
///     brick.draw("peek", |_: &mut eng_core::StartupContext| Ok(()));
/// });
/// ```
pub struct StartupContext<'a> {
    world: &'a mut World,
    kinds: &'a mut [Box<dyn AnyKind>],
    pending: BTreeMap<BevyEntity, String>,
    resolver: EntityResolver,
    last: Option<String>,
}

impl StartupContext<'_> {
    /// Phase 1: reserves an entity handle for a logical ID before any values
    /// are constructed, so entities can point at each other. Logical IDs must
    /// arrive in strictly increasing sorted order, which keeps allocation
    /// deterministic across runs and platforms.
    pub fn allocate(&mut self, logical_id: &str) -> Result<Entity, RuntimeError> {
        if let Some(previous) = self.last.as_deref()
            && logical_id <= previous
        {
            return Err(RuntimeError::new(
                "startup.allocation_order",
                format!("Logical ID {logical_id:?} does not come strictly after {previous:?}."),
                "Allocate entities in sorted logical ID order, each exactly once.",
            ));
        }
        let entity = Entity(self.world.spawn_empty().id());
        self.last = Some(logical_id.into());
        self.pending.insert(entity.0, logical_id.into());
        self.resolver.map.insert(logical_id.into(), entity);
        Ok(entity)
    }

    /// What phase 1 allocated so far.
    pub fn resolver(&self) -> &EntityResolver {
        &self.resolver
    }

    /// Phase 2: constructs an entity's values and attaches them to a handle
    /// phase 1 allocated, registering the entity with its kind. `name` is what
    /// the host calls that kind; the game must call it the same.
    pub fn spawn_prepared<V: Send + Sync + 'static>(
        &mut self,
        entity: Entity,
        name: &str,
        values: V,
    ) -> Result<(), RuntimeError> {
        let Some(logical_id) = self.pending.remove(&entity.0) else {
            return Err(RuntimeError::new(
                "startup.unprepared_entity",
                "spawn_prepared needs an entity allocated by this plan that is not spawned yet.",
                "Allocate the entity in phase 1 and spawn it exactly once.",
            ));
        };
        let kind = self
            .kinds
            .iter_mut()
            .find(|kind| kind.values().0 == std::any::TypeId::of::<V>());
        match kind {
            Some(kind) if kind.name() != name => Err(RuntimeError::new(
                "startup.kind_mismatch",
                format!(
                    "The host spawns {logical_id:?} as a {name:?}, but the game calls entities with values {} {:?}.",
                    std::any::type_name::<V>(),
                    kind.name()
                ),
                "Give the kind one name, in RuntimeBuilder::entity and in the host's registry.",
            )),
            Some(kind) => {
                kind.attach_prepared(self.world, entity.0, Box::new(values));
                Ok(())
            }
            None => Err(RuntimeError::new(
                "startup.unknown_kind",
                format!(
                    "The host spawns {logical_id:?} as a {name:?}, but no entity kind has values {}.",
                    std::any::type_name::<V>()
                ),
                "Register the kind with RuntimeBuilder::entity, with the values that the host spawns.",
            )),
        }
    }

    fn finish(self) -> Result<(), RuntimeError> {
        match self.pending.values().next() {
            Some(logical_id) => Err(RuntimeError::new(
                "startup.unconstructed_entity",
                format!("Entity {logical_id:?} was allocated but never constructed."),
                "Construct every allocated entity with spawn_prepared, or do not allocate it.",
            )),
            None => Ok(()),
        }
    }
}

/// A host-only plan the runtime executes once inside `initialize`, after brick
/// startup systems and `at_start` entities, strictly before tick 0. It exists
/// so hosts (scene loading) can pre-allocate every entity handle before
/// constructing values, which makes forward and mutual entity references
/// representable.
///
/// ```
/// use eng_core::{RuntimeBuilder, StartupPlan};
/// let mut game = RuntimeBuilder::new();
/// game.entity("score", |kind| {
///     kind.at_start(0_i64);
/// });
/// game.with_startup_plan(StartupPlan::new(|ctx| {
///     let extra = ctx.allocate("extra")?;
///     ctx.spawn_prepared(extra, "score", 5_i64)?;
///     Ok(())
/// }));
/// let runtime = game.initialize()?;
/// assert_eq!(runtime.inspect()?.len(), 2);
/// # Ok::<(), eng_core::RuntimeError>(())
/// ```
type PlanRun = dyn FnOnce(&mut StartupContext) -> Result<(), RuntimeError> + Send + Sync;

pub struct StartupPlan {
    run: Box<PlanRun>,
    restores_world: bool,
}

impl StartupPlan {
    pub fn new(
        run: impl FnOnce(&mut StartupContext) -> Result<(), RuntimeError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            run: Box::new(run),
            restores_world: false,
        }
    }

    /// Marks the plan as restoring a saved world: the file already carries
    /// the game's `at_start` entities, so the runtime must not create them
    /// again. Loading an authored scene keeps `at_start`.
    pub fn restoring_world(mut self) -> Self {
        self.restores_world = true;
        self
    }

    pub(crate) fn restores_world(&self) -> bool {
        self.restores_world
    }

    pub(crate) fn execute(
        self,
        world: &mut World,
        kinds: &mut [Box<dyn AnyKind>],
    ) -> Result<(), RuntimeError> {
        let mut ctx = StartupContext {
            world,
            kinds,
            pending: BTreeMap::new(),
            resolver: EntityResolver {
                map: BTreeMap::new(),
            },
            last: None,
        };
        (self.run)(&mut ctx)?;
        ctx.finish()
    }
}
