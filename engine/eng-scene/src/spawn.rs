//! Two-phase scene spawning inside `RuntimeBuilder::initialize`, with
//! constructor errors preserved across the kernel boundary.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use eng_core::{Entity, RuntimeError, StartupContext, StartupPlan};

use crate::registry::{ResolvedValue, SceneValue, TypeRegistry};
use crate::{ExpandedScene, SceneError};

/// Bijective lookup between a scene's logical IDs and the runtime entities
/// they became. Returned after a successful startup so saving can restore
/// every entity's original logical ID.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogicalIdMap {
    by_id: BTreeMap<String, Entity>,
    by_entity: BTreeMap<Entity, String>,
}

impl LogicalIdMap {
    /// The runtime entity a logical ID became.
    pub fn entity(&self, logical_id: &str) -> Option<Entity> {
        self.by_id.get(logical_id).copied()
    }

    /// The logical ID a runtime entity was loaded from.
    pub fn logical_id(&self, entity: Entity) -> Option<&str> {
        self.by_entity.get(&entity).map(String::as_str)
    }

    pub(crate) fn logical_ids(&self) -> impl Iterator<Item = &str> {
        self.by_id.keys().map(String::as_str)
    }

    fn insert(&mut self, logical_id: &str, entity: Entity) {
        self.by_id.insert(logical_id.into(), entity);
        self.by_entity.insert(entity, logical_id.into());
    }
}

/// Why loading a scene into a runtime failed: the scene itself, or an
/// unrelated kernel failure, never a mangled mix of the two.
#[derive(Debug)]
pub enum StartupLoadError {
    Scene(SceneError),
    Runtime(RuntimeError),
}

struct Outcome {
    map: LogicalIdMap,
    error: Option<SceneError>,
}

/// Owns the shared outcome slot between a scene's `StartupPlan` and the host
/// that runs it. `finish` extracts the preserved `SceneError` when a
/// constructor failed and passes unrelated `RuntimeError`s through unchanged.
pub struct SceneStartupHandle {
    outcome: Arc<Mutex<Outcome>>,
}

fn lock(outcome: &Arc<Mutex<Outcome>>) -> Result<MutexGuard<'_, Outcome>, RuntimeError> {
    outcome.lock().map_err(|_poison| {
        RuntimeError::new(
            "startup.outcome_poisoned",
            "The scene startup outcome slot is poisoned.",
            "Do not panic inside a startup plan.",
        )
    })
}

struct PlannedEntity {
    id: String,
    values: BTreeMap<String, SceneValue>,
    source_file: String,
    construct: Arc<crate::registry::Construct>,
    spawn: Arc<crate::registry::Spawn>,
}

fn resolve_values(
    id: &str,
    source_file: &str,
    values: &BTreeMap<String, SceneValue>,
    ctx: &StartupContext,
) -> Result<BTreeMap<String, ResolvedValue>, SceneError> {
    let mut resolved = BTreeMap::new();
    for (field, value) in values {
        let value = match value {
            SceneValue::Entity(target) => match ctx.resolver().resolve(target) {
                Some(entity) => ResolvedValue::Entity(entity),
                None => {
                    return Err(SceneError::new(
                        "scene.dangling_ref",
                        format!("Entity reference {target:?} points at no entity in the scene."),
                        Some(source_file.into()),
                        Some(format!("{id}.{field}")),
                        "Fix the reference or add the missing entity.",
                    ));
                }
            },
            SceneValue::Bool(flag) => ResolvedValue::Bool(*flag),
            SceneValue::I64(number) => ResolvedValue::I64(*number),
            SceneValue::U64(number) => ResolvedValue::U64(*number),
            SceneValue::F32(number) => ResolvedValue::F32(*number),
            SceneValue::String(text) => ResolvedValue::String(text.clone()),
            SceneValue::Null => ResolvedValue::Null,
        };
        resolved.insert(field.clone(), value);
    }
    Ok(resolved)
}

fn fail_with_scene_error(
    slot: &Arc<Mutex<Outcome>>,
    id: &str,
    scene: SceneError,
) -> Result<(), RuntimeError> {
    lock(slot)?.error = Some(scene.clone());
    Err(RuntimeError::new(
        "startup.scene_load",
        format!("Entity {id:?} failed to construct: {}.", scene.message),
        "Fix the scene and restart.",
    ))
}

/// Builds the host-only two-phase startup plan for an expanded scene, plus
/// the handle that recovers the outcome. Phase 1 allocates every entity in
/// sorted logical-ID order; phase 2 resolves references through the allocated
/// handles and constructs values, aborting the whole startup atomically on
/// the first error.
pub fn prepare_scene_startup(
    expanded: ExpandedScene,
    registry: &TypeRegistry,
) -> Result<(StartupPlan, SceneStartupHandle), SceneError> {
    registry.validate()?;
    let restores_world = expanded.restores_world;
    let mut planned = Vec::new();
    for (id, entity) in expanded.entities {
        let (construct, spawn) = registry.adapters(&entity.kind)?;
        planned.push(PlannedEntity {
            id,
            values: entity.values,
            source_file: entity.source_file,
            construct,
            spawn,
        });
    }
    let outcome = Arc::new(Mutex::new(Outcome {
        map: LogicalIdMap::default(),
        error: None,
    }));
    let slot = outcome.clone();
    let plan = StartupPlan::new(move |ctx| {
        // Phase 1: allocate every handle before any construction, in strictly
        // sorted logical-ID order so allocation is deterministic.
        for entity in &planned {
            let allocated = ctx.allocate(&entity.id)?;
            lock(&slot)?.map.insert(&entity.id, allocated);
        }
        // Phase 2: resolve references and construct in the same sorted order.
        for entity in &planned {
            let allocated = ctx.resolver().resolve(&entity.id).ok_or_else(|| {
                RuntimeError::new(
                    "startup.allocation_missing",
                    format!("Entity {:?} was not allocated in phase 1.", entity.id),
                    "Allocate every entity before constructing any.",
                )
            })?;
            let resolved =
                match resolve_values(&entity.id, &entity.source_file, &entity.values, ctx) {
                    Ok(resolved) => resolved,
                    Err(scene) => return fail_with_scene_error(&slot, &entity.id, scene),
                };
            match (entity.construct)(&resolved) {
                Ok(boxed) => (entity.spawn)(ctx, allocated, boxed)?,
                Err(scene) => return fail_with_scene_error(&slot, &entity.id, scene),
            }
        }
        Ok(())
    });
    // A saved file restores the world it captured: at_start entities are
    // already inside it and must not be created again.
    let plan = if restores_world {
        plan.restoring_world()
    } else {
        plan
    };
    Ok((plan, SceneStartupHandle { outcome }))
}

impl SceneStartupHandle {
    /// Extracts the load outcome after `initialize` returns. On constructor
    /// failure the exact original `SceneError` comes back as
    /// `StartupLoadError::Scene`; unrelated kernel failures pass through as
    /// `StartupLoadError::Runtime`.
    pub fn finish<R>(
        self,
        init_result: Result<R, RuntimeError>,
    ) -> Result<(R, LogicalIdMap), StartupLoadError> {
        let (map, error) = match lock(&self.outcome) {
            Ok(mut guard) => (std::mem::take(&mut guard.map), guard.error.clone()),
            Err(poisoned) => return Err(StartupLoadError::Runtime(poisoned)),
        };
        match init_result {
            Ok(ready) => Ok((ready, map)),
            Err(runtime) => match error {
                Some(scene) => Err(StartupLoadError::Scene(scene)),
                None => Err(StartupLoadError::Runtime(runtime)),
            },
        }
    }
}
