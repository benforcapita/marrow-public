//! Scene and prefab files: parse, validate, spawn and save entity worlds.

mod error;
mod expand;
mod format;
mod registry;
mod save;
mod schema;
mod spawn;

pub use error::SceneError;
pub use expand::{
    ExpandedEntity, ExpandedScene, ProjectCheckSummary, SceneFile, SceneFiles,
    expand_and_validate_scene, expand_scene_from, expand_scene_structural,
    validate_prefab_structural, validate_prefab_typed, validate_project, validate_project_from,
    validate_project_structural,
};
pub use format::resolve_project_path;
pub use registry::{
    FieldSpec, KindSchema, ResolvedValue, SceneFieldType, SceneValue, TypeRegistry,
};
pub use save::{save_scene, save_scene_file};
pub use spawn::{LogicalIdMap, SceneStartupHandle, StartupLoadError, prepare_scene_startup};
