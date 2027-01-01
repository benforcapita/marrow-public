//! Depth-first prefab expansion, override precedence, lexical reference
//! resolution and structural/typed validation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::SceneError;
use crate::format::{
    Document, canonical_root, entity_ref, local_id, normalize_relative, parse_document,
    resolve_normalized, resolve_project_path, slash_id,
};
use crate::registry::{SceneFieldType, SceneValue, TypeRegistry};

/// One entity after expansion: flat canonical ID, kind, merged values and the
/// file that last wrote it.
#[derive(Clone, Debug, PartialEq)]
pub struct ExpandedEntity {
    pub id: String,
    pub kind: String,
    pub values: BTreeMap<String, SceneValue>,
    pub source_file: String,
}

/// A fully expanded scene: entities keyed by canonical slash-separated ID.
/// `restores_world` is set when the file was written by `save_scene`: loading
/// it restores a saved world, so the runtime skips `at_start` entities.
#[derive(Clone, Debug, PartialEq)]
pub struct ExpandedScene {
    pub name: Option<String>,
    pub restores_world: bool,
    pub entities: BTreeMap<String, ExpandedEntity>,
    pub source_file: String,
}

/// What a project check covered, in sorted normalized project-relative order.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectCheckSummary {
    pub scenes: Vec<String>,
    pub prefabs: Vec<String>,
}

/// One written value plus the authoring scope that resolves its references
/// and the file that wrote it, which is where errors must point.
struct PendingValue {
    value: SceneValue,
    raw: String,
    author: String,
    file: String,
}

struct PendingEntity {
    kind: String,
    values: BTreeMap<String, PendingValue>,
    source_file: String,
}

fn error(
    code: &'static str,
    message: String,
    file: Option<String>,
    path: Option<String>,
    hint: &str,
) -> SceneError {
    SceneError::new(code, message, file, path, hint)
}

fn join(prefix: &str, id: &str) -> String {
    if prefix.is_empty() {
        id.to_string()
    } else {
        format!("{prefix}/{id}")
    }
}

fn written_kind(value: &SceneValue) -> &'static str {
    match value {
        SceneValue::Bool(_) => "bool",
        SceneValue::I64(_) | SceneValue::U64(_) => "integer",
        SceneValue::F32(_) => "decimal",
        SceneValue::String(_) => "string",
        SceneValue::Entity(_) => "entity",
        SceneValue::Null => "null",
    }
}

pub struct SceneFile {
    pub identity: PathBuf,
    pub bytes: Arc<[u8]>,
}

pub trait SceneFiles {
    fn read(&mut self, path: &str, referenced_by: Option<&str>) -> Result<SceneFile, SceneError>;
    fn list(&mut self, directory: &str, suffix: &str) -> Result<Vec<String>, SceneError>;

    fn resolve_start_scene(&self, path: &str) -> Result<String, SceneError> {
        normalize_relative(path)
    }
}

struct DiskFiles(PathBuf);

impl SceneFiles for DiskFiles {
    fn read(&mut self, path: &str, referenced_by: Option<&str>) -> Result<SceneFile, SceneError> {
        let missing_code = match referenced_by {
            Some(_) => "scene.prefab_not_found",
            None => "scene.invalid_format",
        };
        let identity = resolve_normalized(&self.0, path, missing_code)?;
        let bytes = std::fs::read(self.0.join(&identity)).map_err(|cause| {
            error(
                "scene.invalid_format",
                format!("File {path:?} cannot be read: {cause}."),
                Some(path.into()),
                None,
                "Check the file's permissions.",
            )
        })?;
        Ok(SceneFile {
            identity,
            bytes: bytes.into(),
        })
    }

    fn list(&mut self, directory: &str, suffix: &str) -> Result<Vec<String>, SceneError> {
        discover(&self.0, directory, suffix)
    }

    fn resolve_start_scene(&self, path: &str) -> Result<String, SceneError> {
        resolve_project_path(&self.0, path).map(|(_, display)| display)
    }
}

const MAX_PREFAB_DEPTH: usize = 128;

struct Expander<'a> {
    files: &'a mut dyn SceneFiles,
    stack: Vec<(PathBuf, String)>,
    out: BTreeMap<String, PendingEntity>,
    /// Open expansion frames, innermost last. Each collects the exact
    /// expanded IDs one prefab instance produced, nested instances included,
    /// so overrides never rewrite entities the instance did not produce.
    frames: Vec<Vec<String>>,
}

impl Expander<'_> {
    /// Expands one prefab file under `prefix`, returning the expanded IDs the
    /// instance produced.
    fn expand_file(
        &mut self,
        bytes: &[u8],
        display: &str,
        prefix: &str,
    ) -> Result<Vec<String>, SceneError> {
        let document = parse_document(bytes, display, false)?;
        self.frames.push(Vec::new());
        let result = self.expand_document(&document, display, prefix, false);
        let produced = self.frames.pop().unwrap_or_default();
        if let Some(parent) = self.frames.last_mut() {
            parent.extend(produced.iter().cloned());
        }
        result?;
        Ok(produced)
    }

    fn expand_document(
        &mut self,
        document: &Document,
        display: &str,
        prefix: &str,
        is_root_scene: bool,
    ) -> Result<(), SceneError> {
        for entity in &document.entities {
            let grammar_ok = if is_root_scene {
                slash_id(&entity.id)
            } else {
                local_id(&entity.id)
            };
            if !grammar_ok {
                return Err(error(
                    "scene.invalid_format",
                    format!("Entity ID {:?} violates the logical ID grammar.", entity.id),
                    Some(display.into()),
                    Some(entity.id.clone()),
                    "Use lowercase kebab-case segments joined by \"/\", never the reserved token \"self\".",
                ));
            }
            let expanded_id = join(prefix, &entity.id);
            if let Some(existing) = self.out.get(&expanded_id) {
                return Err(error(
                    "scene.duplicate_entity",
                    format!(
                        "Entity ID {expanded_id:?} is produced both by {:?} and by {display:?}.",
                        existing.source_file
                    ),
                    Some(display.into()),
                    Some(expanded_id),
                    "Rename one of the colliding entities or prefab instances.",
                ));
            }
            let mut values = BTreeMap::new();
            for (name, raw) in &entity.values {
                values.insert(
                    name.clone(),
                    PendingValue {
                        value: raw.value.clone(),
                        raw: raw.raw.clone(),
                        author: prefix.to_string(),
                        file: display.to_string(),
                    },
                );
            }
            if let Some(frame) = self.frames.last_mut() {
                frame.push(expanded_id.clone());
            }
            self.out.insert(
                expanded_id,
                PendingEntity {
                    kind: entity.kind.clone(),
                    values,
                    source_file: display.to_string(),
                },
            );
        }
        let mut instance_ids: Vec<&str> = Vec::new();
        for instance in &document.prefabs {
            if !local_id(&instance.id) {
                return Err(error(
                    "scene.invalid_format",
                    format!(
                        "Prefab instance ID {:?} violates the ID grammar.",
                        instance.id
                    ),
                    Some(display.into()),
                    Some(instance.id.clone()),
                    "Use one lowercase kebab-case segment, never \"self\".",
                ));
            }
            if instance_ids.contains(&instance.id.as_str()) {
                return Err(error(
                    "scene.invalid_format",
                    format!(
                        "Prefab instance ID {:?} is used twice in one file.",
                        instance.id
                    ),
                    Some(display.into()),
                    Some(instance.id.clone()),
                    "Give each prefab instance a unique ID.",
                ));
            }
            instance_ids.push(&instance.id);
            let (child_display, child) = normalize_relative(&instance.prefab)
                .and_then(|path| {
                    self.files
                        .read(&path, Some(display))
                        .map(|file| (path, file))
                })
                .map_err(|mut failure| {
                    if failure.file.is_none() {
                        failure.file = Some(display.into());
                    }
                    failure
                })?;
            if let Some(position) = self
                .stack
                .iter()
                .position(|(canonical, _)| *canonical == child.identity)
            {
                let mut chain: Vec<String> = self.stack[position..]
                    .iter()
                    .map(|(_, display)| display.clone())
                    .collect();
                let real = child.identity.display().to_string().replace('\\', "/");
                chain.push(if child_display == real {
                    child_display
                } else {
                    format!("{child_display} ({real})")
                });
                return Err(error(
                    "scene.prefab_cycle",
                    format!("Prefab cycle: {}.", chain.join(" -> ")),
                    Some(display.into()),
                    None,
                    "Break the cycle; prefabs may not instantiate themselves directly or indirectly.",
                ));
            }
            if self.frames.len() == MAX_PREFAB_DEPTH {
                return Err(error(
                    "scene.invalid_format",
                    format!(
                        "Prefab nesting exceeds {MAX_PREFAB_DEPTH} levels at {child_display:?}."
                    ),
                    Some(display.into()),
                    Some(instance.id.clone()),
                    "Flatten the nested prefab chain.",
                ));
            }
            self.stack.push((child.identity, child_display.clone()));
            let instance_prefix = join(prefix, &instance.id);
            let result = self.expand_file(&child.bytes, &child_display, &instance_prefix);
            self.stack.pop();
            let produced = result?;
            self.apply_overrides(instance, display, prefix, &instance_prefix, &produced)?;
        }
        Ok(())
    }

    fn apply_overrides(
        &mut self,
        instance: &crate::format::PrefabInstance,
        display: &str,
        author: &str,
        instance_prefix: &str,
        produced: &[String],
    ) -> Result<(), SceneError> {
        for (key, fields) in &instance.overrides {
            if !slash_id(key) {
                return Err(error(
                    "scene.invalid_format",
                    format!("Override key {key:?} violates the logical ID grammar."),
                    Some(display.into()),
                    Some(key.clone()),
                    "Use child IDs relative to the prefab instance, joined by \"/\".",
                ));
            }
            let target = join(instance_prefix, key);
            // Only entities this instance produced may be overridden: a
            // direct scene entity that happens to share the ID is not part
            // of the instance and must never be rewritten silently.
            if !produced.contains(&target) {
                return Err(error(
                    "scene.invalid_override",
                    format!(
                        "Override key {key:?} matches no entity produced by prefab instance {instance_prefix:?}."
                    ),
                    Some(display.into()),
                    Some(target.clone()),
                    "Check the prefab's child IDs and fix the override key.",
                ));
            }
            let Some(entry) = self.out.get_mut(&target) else {
                unreachable!("produced IDs are exactly the keys inserted into out")
            };
            for (name, raw) in fields {
                entry.values.insert(
                    name.clone(),
                    PendingValue {
                        value: raw.value.clone(),
                        raw: raw.raw.clone(),
                        author: author.to_string(),
                        file: display.to_string(),
                    },
                );
            }
        }
        Ok(())
    }
}

/// Resolves one written entity reference in lexical authoring scope.
fn resolve_ref(
    written: &str,
    author: &str,
    own_id: &str,
    entities: &BTreeMap<String, PendingEntity>,
    mode: &Mode,
) -> Option<String> {
    if written == "self" {
        return Some(own_id.to_string());
    }
    if let Some(anchored) = written.strip_prefix('/') {
        return entities
            .contains_key(anchored)
            .then(|| anchored.to_string());
    }
    if !author.is_empty() {
        let scoped = join(author, written);
        if entities.contains_key(&scoped) {
            return Some(scoped);
        }
        // In a standalone prefab there is no scene root: an unqualified
        // reference written below the prefab's own root must never bind a
        // same-named prefab-root entity as if it were the scene root. The
        // fallback is deferred until a scene instantiates the prefab.
        if matches!(mode, Mode::StandalonePrefab) {
            return None;
        }
    }
    entities.contains_key(written).then(|| written.to_string())
}

enum Mode {
    Scene,
    StandalonePrefab,
}

/// JSON integers beyond 64 bits are parsed as floats, so only their size shows
/// that the file did not write a decimal.
fn exceeds_integers(value: f32) -> bool {
    value >= u64::MAX as f32 || value <= i64::MIN as f32
}

fn check_value(
    field_type: SceneFieldType,
    optional: bool,
    pending: &PendingValue,
    path: &str,
) -> Result<SceneValue, SceneError> {
    let mismatch = |message: String, hint: &str| {
        error(
            "scene.type_mismatch",
            message,
            Some(pending.file.clone()),
            Some(path.to_string()),
            hint,
        )
    };
    if pending.value == SceneValue::Null {
        return if optional {
            Ok(SceneValue::Null)
        } else {
            Err(mismatch(
                format!("Field {path} is not optional but the file wrote null."),
                "Remove the null or declare the field optional.",
            ))
        };
    }
    let written = &pending.raw;
    match field_type {
        SceneFieldType::Bool => match pending.value {
            SceneValue::Bool(flag) => Ok(SceneValue::Bool(flag)),
            _ => Err(mismatch(
                format!(
                    "Field {path} expects bool but the file wrote {} {written}.",
                    written_kind(&pending.value)
                ),
                "Write true or false.",
            )),
        },
        SceneFieldType::I64 => match pending.value {
            SceneValue::I64(value) => Ok(SceneValue::I64(value)),
            SceneValue::U64(value) if value <= i64::MAX as u64 => Ok(SceneValue::I64(value as i64)),
            SceneValue::U64(_) => Err(mismatch(
                format!("Field {path} expects i64 but {written} is out of range."),
                "Use an integer within i64::MIN..=i64::MAX.",
            )),
            SceneValue::F32(value) if exceeds_integers(value) => Err(mismatch(
                format!("Field {path} expects i64 but {written} is out of range."),
                "Use an integer within i64::MIN..=i64::MAX.",
            )),
            _ => Err(mismatch(
                format!(
                    "Field {path} expects i64 but the file wrote {} {written}.",
                    written_kind(&pending.value)
                ),
                "Write a plain integer, never a decimal like 1.0.",
            )),
        },
        SceneFieldType::U64 => match pending.value {
            SceneValue::U64(value) => Ok(SceneValue::U64(value)),
            SceneValue::I64(_) => Err(mismatch(
                format!("Field {path} expects u64 but {written} is negative."),
                "Use a non-negative integer within 0..=u64::MAX.",
            )),
            SceneValue::F32(value) if exceeds_integers(value) => Err(mismatch(
                format!("Field {path} expects u64 but {written} is out of range."),
                "Use a non-negative integer within 0..=u64::MAX.",
            )),
            _ => Err(mismatch(
                format!(
                    "Field {path} expects u64 but the file wrote {} {written}.",
                    written_kind(&pending.value)
                ),
                "Write a plain integer, never a decimal like 1.0.",
            )),
        },
        SceneFieldType::F32 => match pending.value {
            SceneValue::F32(value) if value.is_finite() => Ok(SceneValue::F32(value)),
            SceneValue::F32(_) => Err(mismatch(
                format!("Field {path} expects f32 but {written} overflows to infinity."),
                "Use a finite f32 number.",
            )),
            SceneValue::I64(value) => Ok(SceneValue::F32(value as f32)),
            SceneValue::U64(value) => Ok(SceneValue::F32(value as f32)),
            _ => Err(mismatch(
                format!(
                    "Field {path} expects f32 but the file wrote {} {written}.",
                    written_kind(&pending.value)
                ),
                "Write a finite number.",
            )),
        },
        SceneFieldType::String => match &pending.value {
            SceneValue::String(text) => Ok(SceneValue::String(text.clone())),
            _ => Err(mismatch(
                format!(
                    "Field {path} expects string but the file wrote {} {written}.",
                    written_kind(&pending.value)
                ),
                "Write a JSON string.",
            )),
        },
        SceneFieldType::Entity => match &pending.value {
            SceneValue::String(text) => Ok(SceneValue::String(text.clone())),
            _ => Err(mismatch(
                format!(
                    "Field {path} expects entity but the file wrote {} {written}.",
                    written_kind(&pending.value)
                ),
                "Write a logical entity ID string.",
            )),
        },
    }
}

fn typed_validate(
    entities: &mut BTreeMap<String, PendingEntity>,
    source_file: &str,
    registry: &TypeRegistry,
    mode: &Mode,
    has_asset: &mut dyn FnMut(&str, &str) -> bool,
) -> Result<(), SceneError> {
    registry.validate()?;
    // Pass 1: kinds, unknown fields, strict types, defaults and required fields.
    for (id, entity) in entities.iter_mut() {
        let schema = registry.kind(&entity.kind).ok_or_else(|| {
            error(
                "scene.unknown_kind",
                format!("Entity {id:?} has unregistered kind {:?}.", entity.kind),
                Some(entity.source_file.clone()),
                Some(id.clone()),
                "Register the kind in the game's TypeRegistry.",
            )
        })?;
        for (field, pending) in &mut entity.values {
            let spec = schema.fields.get(field).ok_or_else(|| {
                error(
                    "scene.unknown_field",
                    format!(
                        "Entity {id:?} writes field {field:?}, which kind {:?} does not declare.",
                        entity.kind
                    ),
                    Some(pending.file.clone()),
                    Some(format!("{id}.{field}")),
                    "Remove the field or declare it in the kind's schema.",
                )
            })?;
            let path = format!("{id}.{field}");
            pending.value = check_value(spec.field_type, spec.optional, pending, &path)?;
        }
        for (field, spec) in &schema.fields {
            if entity.values.contains_key(field) {
                continue;
            }
            let written_in = entity.source_file.clone();
            match (&spec.default, spec.optional) {
                (Some(default), _) => {
                    entity.values.insert(
                        field.clone(),
                        PendingValue {
                            value: default.clone(),
                            raw: String::new(),
                            author: String::new(),
                            file: written_in,
                        },
                    );
                }
                (None, true) => {
                    entity.values.insert(
                        field.clone(),
                        PendingValue {
                            value: SceneValue::Null,
                            raw: String::new(),
                            author: String::new(),
                            file: written_in,
                        },
                    );
                }
                (None, false) => {
                    if matches!(mode, Mode::Scene) {
                        // Completing the field is the scene's job, so the
                        // scene is the file to fix; the message still names
                        // the prefab that wrote the entity.
                        let origin = if written_in == source_file {
                            String::new()
                        } else {
                            format!(" The entity was written by {written_in}.")
                        };
                        return Err(error(
                            "scene.missing_field",
                            format!(
                                "Entity {id:?} omits required field {field:?} after override merging.{origin}"
                            ),
                            Some(source_file.to_string()),
                            Some(format!("{id}.{field}")),
                            "Supply the field in values or in an override.",
                        ));
                    }
                }
            }
        }
    }
    // Pass 2 (immutable): resolve entity references in lexical scope.
    let mut rewrites: Vec<(String, String, String)> = Vec::new();
    for (id, entity) in entities.iter() {
        let schema = registry.kind(&entity.kind).ok_or_else(|| {
            error(
                "scene.unknown_kind",
                format!("Entity {id:?} has unregistered kind {:?}.", entity.kind),
                Some(entity.source_file.clone()),
                Some(id.clone()),
                "Register the kind in the game's TypeRegistry.",
            )
        })?;
        for (field, pending) in &entity.values {
            let spec = match schema.fields.get(field) {
                Some(spec) => spec,
                None => continue,
            };
            if let (Some(kind), SceneValue::String(item)) = (&spec.asset, &pending.value)
                && !has_asset(kind, item)
            {
                return Err(error(
                    "asset.missing_reference",
                    format!("Field {id}.{field} names missing {kind} {item:?}."),
                    Some(pending.file.clone()),
                    Some(format!("{id}.{field}")),
                    "Use an existing ID of this kind or add the item to assets.json.",
                ));
            }
            if spec.field_type != SceneFieldType::Entity {
                continue;
            }
            let written = match &pending.value {
                SceneValue::String(written) => written.clone(),
                _ => continue,
            };
            let path = format!("{id}.{field}");
            if !entity_ref(&written) {
                return Err(error(
                    "scene.invalid_format",
                    format!("Entity reference {written:?} violates the reference grammar."),
                    Some(pending.file.clone()),
                    Some(path),
                    "Use \"self\", a root-anchored \"/path\" or a plain logical ID path.",
                ));
            }
            // Root-anchored references in a standalone prefab never bind
            // locally; they are deferred until scene instantiation.
            if matches!(mode, Mode::StandalonePrefab) && written.starts_with('/') {
                continue;
            }
            match resolve_ref(&written, &pending.author, id, entities, mode) {
                Some(resolved) => {
                    if let Some(target_kind) = &spec.target_kind {
                        let target = entities.get(&resolved).ok_or_else(|| {
                            error(
                                "scene.dangling_ref",
                                format!("Reference {written:?} resolved to nothing."),
                                Some(pending.file.clone()),
                                Some(path.clone()),
                                "Point the reference at an existing entity.",
                            )
                        })?;
                        if target.kind != *target_kind {
                            return Err(error(
                                "scene.type_mismatch",
                                format!(
                                    "Field {field:?} of {id:?} targets {resolved:?} of kind {:?}, not {target_kind:?}.",
                                    target.kind
                                ),
                                Some(pending.file.clone()),
                                Some(path),
                                "Point the reference at an entity of the target kind.",
                            ));
                        }
                    }
                    rewrites.push((id.clone(), field.clone(), resolved));
                }
                None => {
                    // Unresolved unqualified fallback refs in a standalone
                    // prefab are deferred until scene instantiation.
                    if matches!(mode, Mode::StandalonePrefab) {
                        continue;
                    }
                    return Err(error(
                        "scene.dangling_ref",
                        format!("Entity reference {written:?} points at no entity in the scene."),
                        Some(pending.file.clone()),
                        Some(path),
                        "Fix the reference or add the missing entity.",
                    ));
                }
            }
        }
    }
    for (id, field, resolved) in rewrites {
        if let Some(entity) = entities.get_mut(&id)
            && let Some(pending) = entity.values.get_mut(&field)
        {
            pending.value = SceneValue::Entity(resolved);
        }
    }
    Ok(())
}

struct RootExpansion {
    name: Option<String>,
    restores_world: bool,
    entities: BTreeMap<String, PendingEntity>,
    display: String,
}

fn expand_root(
    files: &mut dyn SceneFiles,
    rel: &str,
    mode: Mode,
    registry: Option<&TypeRegistry>,
    has_asset: &mut dyn FnMut(&str, &str) -> bool,
) -> Result<RootExpansion, SceneError> {
    let is_scene = matches!(mode, Mode::Scene);
    let display = normalize_relative(rel)?;
    let file = files.read(&display, None)?;
    let document = parse_document(&file.bytes, &display, is_scene)?;
    let mut expander = Expander {
        files,
        stack: vec![(file.identity, display.clone())],
        out: BTreeMap::new(),
        frames: Vec::new(),
    };
    expander.expand_document(&document, &display, "", is_scene)?;
    if let Some(registry) = registry {
        typed_validate(&mut expander.out, &display, registry, &mode, has_asset)?;
    }
    Ok(RootExpansion {
        name: document.name,
        restores_world: document.restores_world,
        entities: expander.out,
        display,
    })
}

fn strip_pending(entities: BTreeMap<String, PendingEntity>) -> BTreeMap<String, ExpandedEntity> {
    let mut expanded = BTreeMap::new();
    for (id, entity) in entities {
        let mut values = BTreeMap::new();
        for (field, pending) in entity.values {
            values.insert(field, pending.value);
        }
        expanded.insert(
            id.clone(),
            ExpandedEntity {
                id,
                kind: entity.kind,
                values,
                source_file: entity.source_file,
            },
        );
    }
    expanded
}

pub fn expand_scene_from(
    files: &mut dyn SceneFiles,
    path: &str,
    registry: Option<&TypeRegistry>,
    mut has_asset: impl FnMut(&str, &str) -> bool,
) -> Result<ExpandedScene, SceneError> {
    let root = expand_root(files, path, Mode::Scene, registry, &mut has_asset)?;
    Ok(ExpandedScene {
        name: root.name,
        restores_world: root.restores_world,
        entities: strip_pending(root.entities),
        source_file: root.display,
    })
}

pub fn expand_scene_structural(
    project_root: &Path,
    scene_rel: &str,
) -> Result<ExpandedScene, SceneError> {
    expand_scene_from(
        &mut DiskFiles(canonical_root(project_root)?),
        scene_rel,
        None,
        |_, _| false,
    )
}

pub fn expand_and_validate_scene(
    project_root: &Path,
    scene_rel: &str,
    registry: &TypeRegistry,
) -> Result<ExpandedScene, SceneError> {
    expand_scene_from(
        &mut DiskFiles(canonical_root(project_root)?),
        scene_rel,
        Some(registry),
        |_, _| false,
    )
}

pub fn validate_prefab_structural(project_root: &Path, prefab_rel: &str) -> Result<(), SceneError> {
    expand_root(
        &mut DiskFiles(canonical_root(project_root)?),
        prefab_rel,
        Mode::StandalonePrefab,
        None,
        &mut |_, _| false,
    )?;
    Ok(())
}

pub fn validate_prefab_typed(
    project_root: &Path,
    prefab_rel: &str,
    registry: &TypeRegistry,
) -> Result<(), SceneError> {
    expand_root(
        &mut DiskFiles(canonical_root(project_root)?),
        prefab_rel,
        Mode::StandalonePrefab,
        Some(registry),
        &mut |_, _| false,
    )?;
    Ok(())
}

fn check_contained(root: &Path, path: &Path, display: &str) -> Result<(), SceneError> {
    let canonical = std::fs::canonicalize(path).map_err(|cause| {
        error(
            "scene.invalid_format",
            format!("Path {display:?} cannot be read: {cause}."),
            Some(display.into()),
            None,
            "Check the path's permissions.",
        )
    })?;
    if !canonical.starts_with(root) {
        return Err(error(
            "scene.invalid_format",
            format!("Path {display:?} resolves outside the project root."),
            Some(display.into()),
            None,
            "Remove the symlink or keep files inside the project.",
        ));
    }
    Ok(())
}

/// The slash-separated name a scene or prefab is looked up by. A part that is
/// not UTF-8 fails closed, and so does one with a backslash, which only
/// Windows treats as a separator: two such names could collapse into one.
fn project_name(relative: &Path) -> Result<String, SceneError> {
    let refuse = |problem: &str, file: String| {
        error(
            "scene.invalid_format",
            format!("The path {} {problem}.", relative.display()),
            Some(file),
            None,
            "Rename the file or folder with UTF-8 characters and no backslash.",
        )
    };
    let mut parts = Vec::new();
    for part in relative.components() {
        match part.as_os_str().to_str() {
            // The text cannot hold this name, so it points to the folder.
            None => return Err(refuse("is not valid UTF-8", parts.join("/"))),
            Some(name) if name.contains('\\') => {
                let file = relative
                    .to_str()
                    .map_or_else(|| parts.join("/"), Into::into);
                return Err(refuse("contains a backslash", file));
            }
            Some(name) => parts.push(name),
        }
    }
    Ok(parts.join("/"))
}

fn discover(root: &Path, directory: &str, suffix: &str) -> Result<Vec<String>, SceneError> {
    let base = root.join(directory);
    if !base.exists() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    let mut pending = vec![base];
    let mut visited = std::collections::BTreeSet::new();
    while let Some(dir) = pending.pop() {
        let dir_display = dir
            .strip_prefix(root)
            .unwrap_or(&dir)
            .display()
            .to_string()
            .replace('\\', "/");
        check_contained(root, &dir, &dir_display)?;
        let identity = std::fs::canonicalize(&dir).map_err(|cause| {
            error(
                "scene.invalid_format",
                format!("Directory {} cannot be resolved: {cause}.", dir.display()),
                Some(dir_display.clone()),
                None,
                "Remove broken symlinks from scene and prefab directories.",
            )
        })?;
        if !visited.insert(identity) {
            continue;
        }
        let mut entries: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(|cause| {
            error(
                "scene.invalid_format",
                format!("Directory {} cannot be read: {cause}.", dir.display()),
                Some(dir_display.clone()),
                None,
                "Check the directory's permissions.",
            )
        })? {
            entries.push(
                entry
                    .map_err(|cause| {
                        error(
                            "scene.invalid_format",
                            format!("A directory entry cannot be read: {cause}."),
                            Some(dir_display.clone()),
                            None,
                            "Check the directory's permissions.",
                        )
                    })?
                    .path(),
            );
        }
        entries.sort();
        for path in entries {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let shown = relative.display().to_string().replace('\\', "/");
            check_contained(root, &path, &shown)?;
            if path.is_dir() {
                pending.push(path);
            } else if relative
                .as_os_str()
                .as_encoded_bytes()
                .ends_with(suffix.as_bytes())
            {
                found.push(project_name(relative)?);
            }
        }
    }
    Ok(found)
}

pub fn validate_project_from(
    files: &mut dyn SceneFiles,
    start_scene: Option<&str>,
    registry: Option<&TypeRegistry>,
    mut has_asset: impl FnMut(&str, &str) -> bool,
) -> Result<ProjectCheckSummary, SceneError> {
    if let Some(registry) = registry {
        registry.validate()?;
    }
    let mut scenes = files.list("scenes", ".scene.json")?;
    if let Some(start) = start_scene {
        scenes.push(
            files
                .resolve_start_scene(start)
                .map_err(|error| SceneError {
                    file: error.file.or_else(|| Some("game.toml".into())),
                    ..error
                })?,
        );
    }
    scenes.sort();
    scenes.dedup();
    let mut prefabs = files.list("prefabs", ".prefab.json")?;
    prefabs.sort();
    prefabs.dedup();
    for scene in &scenes {
        expand_root(files, scene, Mode::Scene, registry, &mut has_asset)?;
    }
    for prefab in &prefabs {
        expand_root(
            files,
            prefab,
            Mode::StandalonePrefab,
            registry,
            &mut has_asset,
        )?;
    }
    Ok(ProjectCheckSummary { scenes, prefabs })
}

pub fn validate_project_structural(
    project_root: &Path,
    start_scene: Option<&str>,
) -> Result<ProjectCheckSummary, SceneError> {
    validate_project_from(
        &mut DiskFiles(canonical_root(project_root)?),
        start_scene,
        None,
        |_, _| false,
    )
}

pub fn validate_project(
    project_root: &Path,
    start_scene: Option<&str>,
    registry: &TypeRegistry,
) -> Result<ProjectCheckSummary, SceneError> {
    validate_project_from(
        &mut DiskFiles(canonical_root(project_root)?),
        start_scene,
        Some(registry),
        |_, _| false,
    )
}
