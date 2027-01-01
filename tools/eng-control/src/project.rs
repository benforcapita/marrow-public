use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use eng_assets::{Folder, ProjectPath, Revision};
use eng_brick::{BrickManifest, GameManifest, resolve};
use eng_scene::{SceneError, SceneFile, SceneFiles, TypeRegistry};
use serde_json::{Value, json};

use crate::assets::{Project, read_game};
use crate::error::EngineError;

pub(crate) fn is_kebab(value: &str) -> bool {
    !value.is_empty()
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn io_err(path: &Path, err: &std::io::Error) -> EngineError {
    EngineError::io(
        "io.failed",
        format!("{}: {err}", path.display()),
        "Check the path and filesystem permissions.",
    )
    .with_file(path.display().to_string())
}

fn ensure_dir_empty_or_missing(path: &Path) -> Result<(), EngineError> {
    if !path.exists() {
        return Ok(());
    }
    let mut entries = fs::read_dir(path).map_err(|err| io_err(path, &err))?;
    if entries.next().is_some() {
        return Err(EngineError::project(
            "project.already_exists",
            format!("Target directory '{}' is not empty.", path.display()),
            "Choose a new or empty directory.",
        )
        .with_file(path.display().to_string()));
    }
    Ok(())
}

/// Scaffolds a minimal Marrow project directory with `game.toml` and `bricks/`.
pub fn new_project(path: &Path, name: &str) -> Result<Value, EngineError> {
    if path.as_os_str().is_empty() {
        return Err(EngineError::usage(
            "project.invalid_args",
            "Project path cannot be empty.",
            "Pass a non-empty target directory path.",
        ));
    }
    if !is_kebab(name) {
        return Err(EngineError::usage(
            "project.invalid_args",
            format!("Invalid project name {name:?}."),
            "Use lowercase kebab-case (for example 'my-game').",
        ));
    }
    ensure_dir_empty_or_missing(path)?;
    let bricks_dir = path.join("bricks");
    fs::create_dir_all(&bricks_dir).map_err(|err| io_err(&bricks_dir, &err))?;

    let game_toml = path.join("game.toml");
    let content = format!("# Marrow game manifest for {name}\n[bricks]\n");
    fs::write(&game_toml, content).map_err(|err| io_err(&game_toml, &err))?;

    Ok(json!({
        "name": name,
        "path": path.display().to_string(),
        "files": ["game.toml", "bricks/"],
    }))
}

/// Scaffolds a stateless brick under `<root>/bricks/<name>/`.
pub fn new_brick(root: &Path, name: &str, provides: &[String]) -> Result<Value, EngineError> {
    if !is_kebab(name) {
        return Err(EngineError::usage(
            "project.invalid_args",
            format!("Invalid brick name {name:?}."),
            "Use lowercase kebab-case (for example 'wind').",
        ));
    }
    let mut seen_caps = BTreeSet::new();
    for cap in provides {
        if !is_kebab(cap) {
            return Err(EngineError::usage(
                "project.invalid_args",
                format!("Invalid capability name {cap:?}."),
                "Use lowercase kebab-case capability names.",
            ));
        }
        if !seen_caps.insert(cap.as_str()) {
            return Err(EngineError::usage(
                "project.invalid_args",
                format!("Duplicate capability name {cap:?}."),
                "Pass each capability at most once.",
            ));
        }
    }
    let game_toml = root.join("game.toml");
    if !game_toml.is_file() {
        return Err(EngineError::project(
            "project.not_found",
            format!("No game.toml found in '{}'.", root.display()),
            "Run `eng new` first or pass `--path` pointing at a Marrow project.",
        )
        .with_file(game_toml.display().to_string()));
    }

    let brick_dir = root.join("bricks").join(name);
    if brick_dir.exists() {
        return Err(EngineError::project(
            "project.already_exists",
            format!("Brick directory '{}' already exists.", brick_dir.display()),
            "Pick a different brick name or remove the existing directory.",
        )
        .with_file(brick_dir.display().to_string()));
    }
    let src_dir = brick_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|err| io_err(&src_dir, &err))?;

    let mut manifest =
        format!("name = \"{name}\"\nversion = \"0.1.0\"\nstatus = \"in-progress\"\n");
    if !provides.is_empty() {
        let caps: Vec<String> = provides.iter().map(|c| format!("\"{c}\"")).collect();
        manifest.push_str(&format!("provides = [{}]\n", caps.join(", ")));
        for cap in provides {
            manifest.push_str(&format!(
                "\n[capabilities.{cap}]\nevents = []\ncontrols = []\n"
            ));
        }
    }

    let manifest_path = brick_dir.join("brick.toml");
    fs::write(&manifest_path, manifest).map_err(|err| io_err(&manifest_path, &err))?;

    let lib_rs = src_dir.join("lib.rs");
    let stub = format!(
        "//! Stateless Marrow brick `{name}`.\n\
         //! All mutable state lives in game entities; bricks communicate only through events.\n\n\
         use eng_brick::{{ManifestError, NativeBrick}};\n\n\
         pub fn brick() -> Result<NativeBrick, ManifestError> {{\n    \
         NativeBrick::new(\"{name}/brick.toml\", include_str!(\"../brick.toml\"), |_brick| Ok(()))\n\
         }}\n"
    );
    fs::write(&lib_rs, stub).map_err(|err| io_err(&lib_rs, &err))?;

    Ok(json!({
        "name": name,
        "path": brick_dir.display().to_string(),
        "provides": provides,
        "files": [
            format!("bricks/{name}/brick.toml"),
            format!("bricks/{name}/src/lib.rs"),
        ],
    }))
}

pub(crate) fn load_bricks(root: &Path) -> Result<Vec<(String, BrickManifest)>, EngineError> {
    let bricks_dir = root.join("bricks");
    if !bricks_dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&bricks_dir).map_err(|err| io_err(&bricks_dir, &err))? {
        let entry = entry.map_err(|err| io_err(&bricks_dir, &err))?;
        let candidate = entry.path().join("brick.toml");
        if candidate.is_file() {
            paths.push(candidate);
        }
    }
    paths.sort();

    let mut parsed = Vec::new();
    for path in paths {
        let source = fs::read_to_string(&path).map_err(|err| io_err(&path, &err))?;
        let label = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let manifest = BrickManifest::parse(&label, &source)?;
        parsed.push((label, manifest));
    }
    parsed.sort_by(|(pa, a), (pb, b)| {
        a.name()
            .cmp(b.name())
            .then_with(|| a.version().cmp(&b.version()))
            .then_with(|| pa.cmp(pb))
    });
    Ok(parsed)
}

fn game_file(root: &Path) -> Result<PathBuf, EngineError> {
    let game_toml = root.join("game.toml");
    if !game_toml.is_file() {
        return Err(EngineError::project(
            "project.not_found",
            format!("No game.toml found in '{}'.", root.display()),
            "Run `eng new` first or pass `--path` pointing at a Marrow project.",
        )
        .with_file(game_toml.display().to_string()));
    }
    Ok(game_toml)
}

pub(crate) fn open_folder(root: &Path) -> Result<Folder, EngineError> {
    game_file(root)?;
    Ok(Folder::new(root)?)
}

pub(crate) fn load_game(root: &Path) -> Result<GameManifest, EngineError> {
    let game_toml = game_file(root)?;
    let source = fs::read_to_string(&game_toml).map_err(|err| io_err(&game_toml, &err))?;
    Ok(GameManifest::parse("game.toml", &source)?)
}

/// Lists all bricks discovered under `<root>/bricks/*/brick.toml` in sorted order.
pub fn list_bricks(root: &Path) -> Result<Value, EngineError> {
    let _ = load_game(root)?;
    let bricks = load_bricks(root)?;
    let items: Vec<Value> = bricks
        .iter()
        .map(|(path, brick)| {
            let controls: Vec<&str> = brick.controls().keys().map(String::as_str).collect();
            let events: Vec<&str> = brick.events().keys().map(String::as_str).collect();
            let systems: Vec<&str> = brick.systems().keys().map(String::as_str).collect();
            json!({
                "name": brick.name(),
                "version": brick.version().to_string(),
                "path": path,
                "provides": brick.provides(),
                "events": events,
                "systems": systems,
                "controls": controls,
            })
        })
        .collect();
    Ok(json!({ "bricks": items }))
}

/// Validates `game.toml`, all brick manifests, every asset and the structure of
/// every scene and prefab. Entity kinds and fields need
/// [`check_project_with_registry`].
pub fn check_project(root: &Path) -> Result<Value, EngineError> {
    check(root, None)
}

/// Runs every [`check_project`] check and also validates each scene and prefab
/// against the kinds and fields the game registered.
pub fn check_project_with_registry(
    root: &Path,
    registry: &TypeRegistry,
) -> Result<Value, EngineError> {
    check(root, Some(registry))
}

fn check(root: &Path, registry: Option<&TypeRegistry>) -> Result<Value, EngineError> {
    let folder = open_folder(root)?;
    let (snapshot, game) = read_game(&folder)?;
    let plan = check_bricks(root, &game)?;
    Project::load(snapshot, &game, registry)?;
    Ok(plan)
}

fn check_bricks(root: &Path, game: &GameManifest) -> Result<Value, EngineError> {
    let bricks = load_bricks(root)?;
    let available: Vec<&BrickManifest> = bricks.iter().map(|(_, m)| m).collect();
    let plan = resolve(game, &available)?;

    let selected: Vec<Value> = plan
        .bricks()
        .iter()
        .map(|(name, version)| {
            json!({
                "name": name,
                "version": version.to_string(),
            })
        })
        .collect();
    let systems: Vec<Value> = plan
        .systems()
        .iter()
        .map(|sys| {
            json!({
                "brick": sys.brick,
                "system": sys.name,
                "slot": format!("{:?}", sys.slot),
                "after": sys.after,
            })
        })
        .collect();

    Ok(json!({
        "ok": true,
        "bricks": selected,
        "providers": plan.providers(),
        "systems": systems,
    }))
}

/// Checks whether `eng serve` can host the project at `root`.
///
/// Until step 15 dynamic brick linking lands, `eng serve` can only host an
/// empty runtime (no `game.toml`, or a `game.toml` selecting zero bricks).
pub fn ensure_serve_supported(root: &Path) -> Result<(), EngineError> {
    if !root.join("game.toml").is_file() {
        return Ok(());
    }
    let game = load_game(root)?;
    if !game.bricks().is_empty() {
        return Err(EngineError::project(
            "serve.unsupported_game",
            "Cannot serve a project whose game.toml selects bricks yet.",
            "Dynamic brick linking lands in step 15; link bricks in Rust via eng_control::SessionHandle::start or run `eng serve` outside a brick-selecting project.",
        )
        .with_file(root.join("game.toml").display().to_string()));
    }
    Ok(())
}

pub(crate) struct StartScene<'a> {
    pub revision: &'a Revision,
    pub paths: BTreeSet<ProjectPath>,
}

impl SceneFiles for StartScene<'_> {
    fn read(&mut self, path: &str, _: Option<&str>) -> Result<SceneFile, SceneError> {
        let file = ProjectPath::parse(path).map_err(|error| {
            SceneError::new(
                error.code,
                error.message,
                Some(path.into()),
                None,
                error.hint,
            )
        })?;
        let bytes = self.revision.files().get(&file).ok_or_else(|| {
            SceneError::new(
                "scene.invalid_format",
                "The scene file is missing from the revision.",
                Some(path.into()),
                None,
                "Check the start scene and its prefab paths.",
            )
        })?;
        self.paths.insert(file);
        Ok(SceneFile {
            identity: path.into(),
            bytes: bytes.clone(),
        })
    }

    fn list(&mut self, directory: &str, suffix: &str) -> Result<Vec<String>, SceneError> {
        let prefix = format!("{directory}/");
        Ok(self
            .revision
            .files()
            .keys()
            .map(ProjectPath::as_str)
            .filter(|path| path.starts_with(&prefix) && path.ends_with(suffix))
            .map(str::to_owned)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_scene_listing_uses_only_the_revision() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("marrow-scene-list-{}", std::process::id()));
        fs::create_dir_all(root.join("scenes"))?;
        fs::write(root.join("game.toml"), "[bricks]")?;
        let scene = "scenes/demo.scene.json";
        fs::write(root.join(scene), r#"{"schema_version":1,"entities":[]}"#)?;
        let project = Project::open(&Folder::new(&root)?, None)?;
        fs::remove_dir_all(root)?;
        let mut files = StartScene {
            revision: &project.revision,
            paths: BTreeSet::new(),
        };
        assert_eq!(files.list("scenes", ".scene.json")?, [scene]);
        assert!(files.list("prefabs", ".scene.json")?.is_empty());
        assert!(files.list("scenes", ".prefab.json")?.is_empty());
        assert!(files.paths.is_empty());
        Ok(())
    }
}
