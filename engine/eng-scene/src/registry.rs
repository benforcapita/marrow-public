use std::any::{Any, TypeId, type_name};
use std::collections::BTreeMap;
use std::sync::Arc;

use eng_core::{Entity, InspectValue, RuntimeError, StartupContext};

use crate::SceneError;

/// One of the six canonical field types, aligned with `eng_brick::FieldType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneFieldType {
    Bool,
    I64,
    U64,
    F32,
    String,
    Entity,
}

impl SceneFieldType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::I64 => "i64",
            Self::U64 => "u64",
            Self::F32 => "f32",
            Self::String => "string",
            Self::Entity => "entity",
        }
    }
}

/// A value as written in a scene or prefab file. `entity` references stay
/// logical ID strings until expansion resolves them.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneValue {
    Bool(bool),
    I64(i64),
    U64(u64),
    F32(f32),
    String(String),
    Entity(String),
    Null,
}

impl SceneValue {
    pub fn field_type(&self) -> Option<SceneFieldType> {
        match self {
            Self::Bool(_) => Some(SceneFieldType::Bool),
            Self::I64(_) => Some(SceneFieldType::I64),
            Self::U64(_) => Some(SceneFieldType::U64),
            Self::F32(_) => Some(SceneFieldType::F32),
            Self::String(_) => Some(SceneFieldType::String),
            Self::Entity(_) => Some(SceneFieldType::Entity),
            Self::Null => None,
        }
    }
}

/// A value after entity references resolve to concrete runtime handles.
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedValue {
    Bool(bool),
    I64(i64),
    U64(u64),
    F32(f32),
    String(String),
    Entity(Entity),
    Null,
}

/// One declared field of an entity kind.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldSpec {
    pub name: String,
    pub field_type: SceneFieldType,
    pub optional: bool,
    pub default: Option<SceneValue>,
    pub target_kind: Option<String>,
    pub asset: Option<String>,
}

/// The declared shape of one entity kind: its name and its fields.
#[derive(Clone, Debug, PartialEq)]
pub struct KindSchema {
    pub name: String,
    pub fields: BTreeMap<String, FieldSpec>,
}

pub(crate) type Construct =
    dyn Fn(&BTreeMap<String, ResolvedValue>) -> Result<Box<dyn Any>, SceneError> + Send + Sync;
type Inspect = dyn Fn(&dyn Any) -> BTreeMap<String, InspectValue> + Send + Sync;
pub(crate) type Spawn =
    dyn Fn(&mut StartupContext, Entity, Box<dyn Any>) -> Result<(), RuntimeError> + Send + Sync;

struct RegisteredKind {
    schema: KindSchema,
    type_id: TypeId,
    type_name: &'static str,
    construct: Arc<Construct>,
    inspect: Box<Inspect>,
    spawn: Arc<Spawn>,
}

fn kebab(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().enumerate().all(|(index, byte)| {
            matches!(
                (index == 0, byte),
                (true, b'a'..=b'z') | (false, b'a'..=b'z' | b'0'..=b'9' | b'-')
            )
        })
}

fn snake(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().enumerate().all(|(index, byte)| {
            matches!(
                (index == 0, byte),
                (true, b'a'..=b'z') | (false, b'a'..=b'z' | b'0'..=b'9' | b'_')
            )
        })
}

fn invalid(message: String, hint: &str) -> SceneError {
    SceneError::new("scene.invalid_format", message, None, None, hint)
}

fn mismatch(message: String, hint: &str) -> SceneError {
    SceneError::new("scene.type_mismatch", message, None, None, hint)
}

/// One table describing every reflectable entity kind. Validation, spawning,
/// inspection parity, saving and JSON Schema generation all read from it.
#[derive(Default)]
pub struct TypeRegistry {
    kinds: BTreeMap<String, RegisteredKind>,
}

impl TypeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one entity kind. Cross-kind `target_kind` existence is not
    /// checked here so self- and mutually-referencing kinds can register in
    /// any order; `validate` checks it.
    pub fn register<V: Send + Sync + 'static>(
        &mut self,
        schema: KindSchema,
        construct: fn(&BTreeMap<String, ResolvedValue>) -> Result<V, SceneError>,
        inspect: fn(&V) -> BTreeMap<String, InspectValue>,
    ) -> Result<&mut Self, SceneError> {
        if !kebab(&schema.name) {
            return Err(invalid(
                format!("Kind name {:?} is not lowercase kebab-case.", schema.name),
                "Use lowercase kebab-case such as \"fighter\" or \"wave-scout\".",
            ));
        }
        if self.kinds.contains_key(&schema.name) {
            return Err(invalid(
                format!("Kind {:?} is registered twice.", schema.name),
                "Register each kind once.",
            ));
        }
        let type_id = TypeId::of::<V>();
        if let Some(other) = self.kinds.values().find(|kind| kind.type_id == type_id) {
            return Err(invalid(
                format!(
                    "Kinds {:?} and {:?} share the Rust value type {}.",
                    other.schema.name, schema.name, other.type_name
                ),
                "Give each kind its own value type.",
            ));
        }
        for (key, spec) in &schema.fields {
            if *key != spec.name || !snake(&spec.name) {
                return Err(invalid(
                    format!("Field name {:?} is not lowercase snake_case.", spec.name),
                    "Use lowercase snake_case such as \"health\" or \"max_speed\".",
                ));
            }
            if spec.target_kind.is_some() && spec.field_type != SceneFieldType::Entity {
                return Err(invalid(
                    format!(
                        "Field {:?} declares target_kind but is not an entity field.",
                        spec.name
                    ),
                    "Set target_kind only on entity fields.",
                ));
            }
            if let Some(kind) = &spec.asset
                && (spec.field_type != SceneFieldType::String
                    || !matches!(
                        kind.as_str(),
                        "image" | "sprite" | "map" | "mesh" | "font" | "clip"
                    ))
            {
                return Err(invalid(
                    format!(
                        "Field {:?} cannot reference asset kind {kind:?}.",
                        spec.name
                    ),
                    "Set asset only on a string field, using image, sprite, map, mesh, font or clip.",
                ));
            }
            if let Some(default) = &spec.default {
                match default {
                    SceneValue::Null if !spec.optional => {
                        return Err(mismatch(
                            format!(
                                "Field {:?} is not optional but defaults to null.",
                                spec.name
                            ),
                            "Make the field optional or give it a non-null default.",
                        ));
                    }
                    SceneValue::Null => {}
                    _ if spec.field_type == SceneFieldType::Entity => {
                        return Err(mismatch(
                            format!("Entity field {:?} declares a literal default.", spec.name),
                            "Entity fields default to null or nothing; references are written per entity.",
                        ));
                    }
                    value if value.field_type() != Some(spec.field_type) => {
                        return Err(mismatch(
                            format!(
                                "Field {:?} defaults to a value that is not {}.",
                                spec.name,
                                spec.field_type.as_str()
                            ),
                            "Match the default's type to the field type.",
                        ));
                    }
                    SceneValue::F32(value) if !value.is_finite() => {
                        return Err(mismatch(
                            format!("Field {:?} defaults to a non-finite f32.", spec.name),
                            "Use a finite f32 default.",
                        ));
                    }
                    _ => {}
                }
            }
        }
        let name = schema.name.clone();
        self.kinds.insert(
            name.clone(),
            RegisteredKind {
                schema,
                type_id,
                type_name: type_name::<V>(),
                construct: Arc::new(move |values| {
                    construct(values).map(|value| Box::new(value) as Box<dyn Any>)
                }),
                inspect: Box::new(move |any| match any.downcast_ref::<V>() {
                    Some(value) => inspect(value),
                    None => BTreeMap::new(),
                }),
                spawn: Arc::new(move |ctx, entity, boxed| {
                    let concrete = boxed.downcast::<V>().map_err(|_value| {
                        RuntimeError::new(
                            "startup.kind_mismatch",
                            format!("A constructed value is not {}.", type_name::<V>()),
                            "Construct values with the kind's registered constructor.",
                        )
                    })?;
                    ctx.spawn_prepared(entity, &name, *concrete)
                }),
            },
        );
        Ok(self)
    }

    /// Every registered kind's schema, in sorted kind-name order.
    pub fn kinds(&self) -> impl Iterator<Item = &KindSchema> {
        self.kinds.values().map(|kind| &kind.schema)
    }

    /// The schema of one registered kind.
    pub fn kind(&self, name: &str) -> Option<&KindSchema> {
        self.kinds.get(name).map(|kind| &kind.schema)
    }

    /// Runs a kind's pure constructor on resolved values. Used when spawning.
    pub fn construct(
        &self,
        kind: &str,
        values: &BTreeMap<String, ResolvedValue>,
    ) -> Result<Box<dyn Any>, SceneError> {
        let registered = self.kinds.get(kind).ok_or_else(|| {
            SceneError::new(
                "scene.unknown_kind",
                format!("Kind {kind:?} is not registered."),
                None,
                None,
                "Register the kind in the game's TypeRegistry.",
            )
        })?;
        (registered.construct)(values)
    }

    /// Runs a kind's pure inspection projection on a constructed value.
    pub fn inspect(
        &self,
        kind: &str,
        value: &dyn Any,
    ) -> Result<BTreeMap<String, InspectValue>, SceneError> {
        let registered = self.kinds.get(kind).ok_or_else(|| {
            SceneError::new(
                "scene.unknown_kind",
                format!("Kind {kind:?} is not registered."),
                None,
                None,
                "Register the kind in the game's TypeRegistry.",
            )
        })?;
        Ok((registered.inspect)(value))
    }

    /// The construct and spawn adapters for one kind, for moving into a
    /// startup plan's `'static` closure.
    pub(crate) fn adapters(&self, kind: &str) -> Result<(Arc<Construct>, Arc<Spawn>), SceneError> {
        let registered = self.kinds.get(kind).ok_or_else(|| {
            SceneError::new(
                "scene.unknown_kind",
                format!("Kind {kind:?} is not registered."),
                None,
                None,
                "Register the kind in the game's TypeRegistry.",
            )
        })?;
        Ok((registered.construct.clone(), registered.spawn.clone()))
    }

    /// Checks every `target_kind` against the registered kinds.
    pub fn validate(&self) -> Result<(), SceneError> {
        for kind in self.kinds.values() {
            for spec in kind.schema.fields.values() {
                if let Some(target) = &spec.target_kind
                    && !self.kinds.contains_key(target)
                {
                    return Err(SceneError::new(
                        "scene.unknown_kind",
                        format!(
                            "Field {:?} of kind {:?} targets unregistered kind {target:?}.",
                            spec.name, kind.schema.name
                        ),
                        None,
                        None,
                        "Register the target kind or remove target_kind.",
                    ));
                }
            }
        }
        Ok(())
    }
}
