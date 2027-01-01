use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use eng_control::{EngineError, Request, dispatch_offline};
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project {
    folder: PathBuf,
}

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let folder =
            std::env::temp_dir().join(format!("marrow-break-scenes-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let project = Self { folder };
        fs::create_dir_all(project.at("scenes"))?;
        fs::create_dir_all(project.at("prefabs"))?;
        project.start("scenes/a.scene.json")?;
        project.scene("prefabs/b.prefab.json")?;
        fs::write(project.at("prefabs/b.prefab.json"), prefab())?;
        Ok(project)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.join("game").join(name)
    }

    fn start(&self, path: &str) -> Test {
        Ok(fs::write(
            self.at("game.toml"),
            format!("start_scene = {}\n[bricks]\n", json!(path)),
        )?)
    }

    fn scene(&self, prefab: &str) -> Test {
        Ok(fs::write(
            self.at("scenes/a.scene.json"),
            json!({"schema_version":1,"prefabs":[{"id":"one","prefab":prefab}]}).to_string(),
        )?)
    }

    fn list(&self) -> Result<Value, EngineError> {
        ask("asset.list", json!({"path":self.at(".")}))
    }

    fn refusal(&self) -> Option<EngineError> {
        self.list().err()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn prefab() -> String {
    json!({"schema_version":1,"entities":[{"id":"x","kind":"y"}]}).to_string()
}

fn ask(command: &str, params: Value) -> Result<Value, EngineError> {
    dispatch_offline(&Request::new(command, params))
}

const OUTSIDE: [&str; 9] = [
    "../other/a.scene.json",
    "scenes/../../other/a.scene.json",
    "scenes/../scenes/a.scene.json",
    "..\\other\\a.scene.json",
    "/etc/passwd",
    "\\etc\\passwd",
    "C:/a.scene.json",
    "C:\\a.scene.json",
    "file:///etc/passwd",
];

#[test]
fn a_start_scene_or_a_prefab_cannot_be_outside_the_project() -> Test {
    let project = Project::new("outside")?;
    project.list()?;
    for path in OUTSIDE {
        project.start(path)?;
        let refused = project.refusal().ok_or_else(|| format!("start {path}"))?;
        assert_eq!(refused.file(), Some("game.toml"), "{path}: {refused:?}");
        project.start("scenes/a.scene.json")?;
        project.scene(path)?;
        let refused = project.refusal().ok_or_else(|| format!("prefab {path}"))?;
        assert_eq!(
            refused.file(),
            Some("scenes/a.scene.json"),
            "{path}: {refused:?}"
        );
        project.scene("prefabs/b.prefab.json")?;
    }
    project.list()?;
    Ok(())
}

#[test]
fn a_linked_file_outside_the_project_is_refused_wherever_it_is_named() -> Test {
    for name in ["game.toml", "scenes/a.scene.json", "prefabs/b.prefab.json"] {
        let project = Project::new(&format!("link-{}", name.replace(['/', '.'], "-")))?;
        let secret = project.folder.join("secret");
        fs::rename(project.at(name), &secret)?;
        symlink(&secret, project.at(name))?;
        let refused = project.refusal().ok_or_else(|| format!("took {name}"))?;
        assert!(
            matches!(
                refused.code.as_str(),
                "asset.invalid_path" | "scene.invalid_format"
            ),
            "{name}: {refused:?}"
        );
        let out = project.folder.join("out.pack");
        let packed = ask("asset.pack", json!({"path":project.at("."),"out":out}));
        assert_eq!(
            packed.err().map(|error| error.code),
            Some(refused.code),
            "{name}"
        );
        assert!(!out.exists(), "{name}");
    }
    Ok(())
}

#[test]
fn a_prefab_named_in_another_case_is_a_missing_file() -> Test {
    let project = Project::new("case")?;
    project.scene("prefabs/B.prefab.json")?;
    let refused = project.refusal().ok_or("took another case")?;
    assert!(
        matches!(
            refused.code.as_str(),
            "asset.missing_file" | "scene.prefab_not_found"
        ),
        "{refused:?}"
    );
    assert!(refused.hint.contains("b.prefab.json"), "{refused:?}");
    Ok(())
}

#[test]
fn the_scene_path_rule_finds_the_same_entry_loose_and_packed() -> Test {
    let project = Project::new("forms")?;
    for (start, prefab) in [
        ("scenes/a.scene.json", "prefabs/b.prefab.json"),
        (".\\scenes\\a.scene.json", "prefabs\\b.prefab.json"),
        ("scenes//a.scene.json", "./prefabs//./b.prefab.json"),
    ] {
        project.start(start)?;
        project.scene(prefab)?;
        let loose = project.list()?;
        let out = project.folder.join("game.pack");
        ask("asset.pack", json!({"path":project.at("."),"out":out}))?;
        assert_eq!(ask("asset.list", json!({"pack":out}))?, loose, "{start}");
        let paths: Vec<_> = loose["files"]
            .as_array()
            .ok_or("no files")?
            .iter()
            .filter_map(|file| file["path"].as_str())
            .collect();
        assert_eq!(paths, ["prefabs/b.prefab.json", "scenes/a.scene.json"]);
    }
    Ok(())
}

#[test]
fn prefabs_that_refer_in_circles_are_refused() -> Test {
    let project = Project::new("circle")?;
    let refer = |prefab: &str| {
        json!({"schema_version":1,"prefabs":[{"id":"next","prefab":prefab}]}).to_string()
    };
    fs::write(
        project.at("prefabs/b.prefab.json"),
        refer("prefabs/c.prefab.json"),
    )?;
    fs::write(
        project.at("prefabs/c.prefab.json"),
        refer("prefabs/b.prefab.json"),
    )?;
    assert_eq!(
        project.refusal().map(|error| error.code),
        Some("scene.prefab_cycle".into())
    );
    Ok(())
}

#[test]
fn a_hostile_pack_file_is_an_error_and_not_a_crash() -> Test {
    let project = Project::new("packs")?;
    let out = project.folder.join("game.pack");
    ask("asset.pack", json!({"path":project.at("."),"out":out}))?;
    let whole = fs::read(&out)?;
    let hostile = project.folder.join("hostile.pack");
    let open = |bytes: &[u8]| -> Test<Result<Value, EngineError>> {
        fs::write(&hostile, bytes)?;
        Ok(ask("asset.list", json!({"pack":hostile})))
    };
    for end in 0..whole.len() {
        let refused = open(&whole[..end])?.err().ok_or("took part of a pack")?;
        assert_eq!(refused.code, "asset.invalid_pack", "{end} bytes");
    }
    let mut indexed = Vec::new();
    for (name, code) in [
        ("game.toml", "asset.missing_file"),
        ("prefabs/b.prefab.json", "scene.prefab_not_found"),
        ("scenes/a.scene.json", "scene.invalid_format"),
    ] {
        let start = whole
            .windows(name.len())
            .position(|part| part == name.as_bytes())
            .ok_or("no name in the pack")?;
        indexed.push((start..start + name.len(), code));
    }
    for at in 0..whole.len() {
        let code = indexed
            .iter()
            .find(|(name, _)| name.contains(&at))
            .map_or("asset.invalid_pack", |(_, code)| code);
        let mut bytes = whole.clone();
        bytes[at] ^= 0x01;
        assert_eq!(
            open(&bytes)?.err().map(|error| error.code),
            Some(code.into()),
            "byte {at}"
        );
    }
    assert_eq!(
        ask("asset.list", json!({"pack":project.folder}))
            .err()
            .map(|error| error.code),
        Some("io.failed".into())
    );
    Ok(())
}

#[test]
fn a_refused_pack_leaves_nothing_beside_the_old_one() -> Test {
    let project = Project::new("leftover")?;
    let beside = project.folder.join("packs");
    fs::create_dir_all(&beside)?;
    let out = beside.join("game.pack");
    ask("asset.pack", json!({"path":project.at("."),"out":out}))?;
    let before = fs::read(&out)?;
    project.scene("prefabs/none.prefab.json")?;
    assert_eq!(
        ask("asset.pack", json!({"path":project.at("."),"out":out}))
            .err()
            .map(|error| error.code),
        Some("scene.prefab_not_found".into())
    );
    assert_eq!(fs::read(&out)?, before);
    assert_eq!(names(&beside)?, ["game.pack"]);
    Ok(())
}

fn names(folder: &Path) -> Test<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        names.push(entry?.file_name().to_str().ok_or("not UTF-8")?.to_owned());
    }
    names.sort();
    Ok(names)
}
