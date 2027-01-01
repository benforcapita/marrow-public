use std::fs;
use std::path::PathBuf;

use eng_assets::{AssetError, Folder, Manifest, ProjectPath, Source, Stamp};

type Checked = Result<(), Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn new(label: &str) -> std::io::Result<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-assets-{label}-{}", std::process::id()));
        fs::create_dir(&root)?;
        Ok(Self(root))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_path_that_leaves_the_project_is_refused() {
    for p in [
        "../x.png",
        "/x.png",
        r"a\b.png",
        "c:x.png",
        "a/./b.png",
        "a%2fb.png",
        "",
        ".",
        "..",
        "a/../x.png",
        "a//x.png",
        "a/",
        "a/\0b.png",
    ] {
        assert_eq!(
            ProjectPath::parse(p).map_err(|e| e.code),
            Err("asset.invalid_path"),
            "{p:?}"
        );
    }
}

#[test]
fn a_project_path_preserves_the_spelling() -> Result<(), AssetError> {
    let path = "Side.View/雪/hero..1.png";
    assert_eq!(ProjectPath::parse(path)?.as_str(), path);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_link_that_leaves_the_project_is_refused() -> Checked {
    use std::os::unix::fs::symlink;

    let project = Project::new("escape")?;
    let root = project.0.join("game");
    let outside = project.0.join("game-copy");
    fs::create_dir_all(root.join("art"))?;
    fs::create_dir(&outside)?;
    fs::write(outside.join("secret"), b"outside")?;
    symlink("../../game-copy/secret", root.join("art/link"))?;
    symlink(&outside, root.join("away"))?;
    let folder = Folder::new(root)?;
    for name in ["art/link", "away/secret"] {
        let path = ProjectPath::parse(name)?;
        assert_eq!(
            folder.read(&path).map_err(|e| e.code),
            Err("asset.invalid_path")
        );
        assert_eq!(
            folder.stamp(&path).map_err(|e| e.code),
            Err("asset.invalid_path")
        );
    }
    for name in ["away", "art"] {
        let directory = ProjectPath::parse(name)?;
        assert_eq!(
            folder.list(&directory).map_err(|e| e.code),
            Err("asset.invalid_path")
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_listing_prefers_real_folders_and_follows_links_to_other_folders() -> Checked {
    use std::os::unix::fs::symlink;

    let project = Project::new("scene-links")?;
    let scenes = project.0.join("scenes");
    fs::create_dir_all(scenes.join("a/nested"))?;
    fs::write(scenes.join("a/one.scene.json"), "{}")?;
    fs::write(scenes.join("a/nested/two.scene.json"), "{}")?;
    fs::create_dir(project.0.join("shared"))?;
    fs::write(project.0.join("shared/three.scene.json"), "{}")?;
    symlink("a", scenes.join("0"))?;
    symlink("a/nested", scenes.join("z"))?;
    symlink("../shared", scenes.join("extra"))?;

    let folder = Folder::new(&project.0)?;
    assert_eq!(
        folder.list(&ProjectPath::parse("scenes")?)?,
        [
            ProjectPath::parse("scenes/a/nested/two.scene.json")?,
            ProjectPath::parse("scenes/a/one.scene.json")?,
            ProjectPath::parse("scenes/extra/three.scene.json")?,
        ]
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_link_inside_the_project_can_be_read() -> Checked {
    let project = Project::new("inside")?;
    fs::create_dir(project.0.join("art"))?;
    fs::write(project.0.join("source"), b"inside")?;
    std::os::unix::fs::symlink("../source", project.0.join("art/link"))?;
    let folder = Folder::new(&project.0)?;
    assert_eq!(folder.read(&ProjectPath::parse("art/link")?)?, b"inside");
    Ok(())
}

#[test]
fn a_path_in_another_case_is_missing() -> Checked {
    let project = Project::new("case")?;
    fs::create_dir(project.0.join("art"))?;
    fs::write(project.0.join("art/hero.png"), b"hero")?;
    let folder = Folder::new(&project.0)?;
    for (name, spelling) in [("art/Hero.png", "hero.png"), ("Art/hero.png", "art")] {
        let path = ProjectPath::parse(name)?;
        let error = folder
            .read(&path)
            .err()
            .ok_or("Read a different spelling")?;
        assert_eq!(error.code, "asset.missing_file");
        assert_eq!(error.file.as_deref(), Some(name));
        assert!(error.hint.contains(spelling), "{error}");
        assert_eq!(
            folder.stamp(&path).map_err(|e| e.code),
            Err("asset.missing_file")
        );
    }
    assert_eq!(
        folder.list(&ProjectPath::parse("Art")?).map_err(|e| e.code),
        Err("asset.missing_file")
    );
    assert_eq!(folder.read(&ProjectPath::parse("art/hero.png")?)?, b"hero");
    Ok(())
}

#[test]
fn a_case_hint_uses_the_first_spelling_in_path_order() -> Checked {
    let project = Project::new("spellings")?;
    fs::write(project.0.join("Hero.png"), b"upper")?;
    let lower = project.0.join("hero.png");
    let folder = Folder::new(&project.0)?;
    if !lower.try_exists()? {
        fs::write(lower, b"lower")?;
        assert_eq!(folder.read(&ProjectPath::parse("hero.png")?)?, b"lower");
    }
    let error = folder
        .read(&ProjectPath::parse("HERO.png")?)
        .err()
        .ok_or("Read a different spelling")?;
    assert_eq!(error.code, "asset.missing_file");
    assert!(error.hint.contains("Hero.png"), "{error}");
    Ok(())
}

#[test]
fn missing_roots_and_non_directory_parents_report_missing_file() -> Checked {
    let project = Project::new("missing")?;
    let root = project.0.join("absent");
    assert_eq!(
        Folder::new(root).err().map(|e| e.code),
        Some("asset.missing_file")
    );
    fs::write(project.0.join("art"), b"file")?;
    let folder = Folder::new(&project.0)?;
    let path = ProjectPath::parse("art/hero.png")?;
    assert_eq!(
        folder.read(&path).map_err(|e| (e.code, e.file)),
        Err(("asset.missing_file", Some("art/hero.png".into())))
    );
    Ok(())
}

#[test]
fn a_folder_lists_sorted_paths_and_stamps_the_files_it_reads() -> Checked {
    let project = Project::new("source")?;
    let folder: Box<dyn Source> = Box::new(Folder::new(&project.0)?);
    let art = ProjectPath::parse("art")?;
    let hero = ProjectPath::parse("art/hero.png")?;
    assert_eq!(folder.stamp(&hero)?, None);
    assert_eq!(
        folder.read(&hero).map_err(|e| e.code),
        Err("asset.missing_file")
    );
    assert!(folder.list(&art)?.is_empty());
    fs::create_dir_all(project.0.join("art/bg"))?;
    let file = project.0.join(hero.as_str());
    fs::write(&file, b"pixels")?;
    fs::write(project.0.join("art/bg/sky.png"), b"sky")?;
    assert_eq!(folder.read(&hero)?, b"pixels");
    assert_eq!(
        folder.stamp(&hero)?,
        Some(Stamp {
            length: 6,
            modified: file.metadata()?.modified()?,
        })
    );
    assert_eq!(
        folder.list(&art)?,
        [ProjectPath::parse("art/bg/sky.png")?, hero]
    );
    Ok(())
}

#[test]
fn a_file_at_256_mib_is_read_through_its_last_byte() -> Checked {
    use std::io::{Seek, SeekFrom, Write};

    const LIMIT: u64 = 256 * 1024 * 1024;
    let project = Project::new("limit")?;
    let mut file = fs::File::create(project.0.join("full"))?;
    file.seek(SeekFrom::Start(LIMIT - 1))?;
    file.write_all(&[42])?;
    let folder = Folder::new(&project.0)?;
    assert_eq!(
        folder
            .read(&ProjectPath::parse("full")?)
            .map(|bytes| (bytes.len() as u64, bytes.last().copied())),
        Ok((LIMIT, Some(42)))
    );
    Ok(())
}

#[test]
fn a_file_over_256_mib_is_refused() -> Checked {
    let project = Project::new("size")?;
    fs::File::create(project.0.join("large"))?.set_len(256 * 1024 * 1024 + 1)?;
    let folder = Folder::new(&project.0)?;
    assert_eq!(
        folder
            .read(&ProjectPath::parse("large")?)
            .map_err(|e| e.code),
        Err("asset.invalid_data")
    );
    Ok(())
}

fn invalid_manifest(bytes: &[u8]) {
    assert_eq!(
        Manifest::parse(bytes).map_err(|e| e.code),
        Err("asset.invalid_manifest"),
        "{bytes:?}"
    );
}

#[test]
fn a_repeated_key_is_refused() {
    for document in [
        r#"{"schema_version":1,"images":{"hero":"a","hero":"b"}}"#,
        r#"{"schema_version":1,"clips":{"a":"a","\u0061":"b"}}"#,
        r#"{"schema_version":1,"meshes":{"a":"a","a":"a"}}"#,
        r#"{"schema_version":1,"images":{},"images":{}}"#,
        r#"{"schema_version":1,"schema_version":1}"#,
        r#"{"schema_version":1,"fonts":{"a":{"image":"i","cell_width":1,"cell_height":2,"columns":3,"columns":4}}}"#,
        r#"{"schema_version":1,"fonts":{"a":{"image":"i","cell_width":1,"cell_height":2,"columns":3},"a":{"image":"i","cell_width":1,"cell_height":2,"columns":3}}}"#,
    ] {
        invalid_manifest(document.as_bytes());
    }
}

#[test]
fn an_unknown_field_is_refused() {
    for document in [
        r#"{"schema_version":1,"sounds":{}}"#,
        r#"{"schema_version":1,"fonts":{"a":{"image":"i","cell_width":1,"cell_height":2,"columns":3,"extra":4}}}"#,
        r#"{"schema_version":1,"maps":{"a":{"image":"i","tile":1,"columns":1,"rows":1,"cells":[0],"units_per_pixel":1,"extra":4}}}"#,
        r#"{"schema_version":1,"sprites":{"a":{"image":"i","x":0,"y":0,"width":1,"height":2,"frames":1,"pivot_x":0,"pivot_y":0,"units_per_pixel":1,"extra":4}}}"#,
    ] {
        invalid_manifest(document.as_bytes());
    }
}

#[test]
fn an_id_with_a_hash_is_refused() {
    invalid_manifest(br##"{"schema_version":1,"images":{"crate#texture":"a.png"}}"##);
}

#[test]
fn ids_are_lowercase_nonempty_parts_even_in_references() {
    for id in ["", "/a", "a/", "a//b", "a.b", "A", "a b", "é"] {
        invalid_manifest(format!(r#"{{"schema_version":1,"images":{{"{id}":"x"}}}}"#).as_bytes());
    }
    invalid_manifest(br#"{"schema_version":1,"fonts":{"a":{"image":"BAD","cell_width":1,"cell_height":2,"columns":3}}}"#);
}

#[test]
fn a_manifest_error_names_its_file_and_line() -> Checked {
    for (document, line) in [
        ("{\n  \"schema_version\": 1,\n  \"images\": false\n}", 3),
        (
            "{\n  \"schema_version\": 1,\n  \"clips\": {\n    \"a\":\"x\", \"a\":\"y\"}\n}",
            4,
        ),
        ("{\n  \"schema_version\": 1,\n  !\n}", 3),
    ] {
        let error = Manifest::parse(document.as_bytes())
            .err()
            .ok_or("Read a broken manifest")?;
        assert_eq!(error.code, "asset.invalid_manifest");
        assert_eq!(error.file.as_deref(), Some("assets.json"));
        assert_eq!(error.line, Some(line));
        assert!(!error.message.is_empty());
        assert!(!error.hint.is_empty());
        let json = serde_json::to_value(&error)?;
        assert_eq!(json["file"], "assets.json");
        assert_eq!(json["line"], line);
    }
    Ok(())
}

#[test]
fn a_manifest_shape_error_says_which_object_is_expected() -> Checked {
    for (document, expected) in [
        (r#"{"schema_version":1,"fonts":[]}"#, "unique asset IDs"),
        (r#"{"schema_version":1,"fonts":{"a":[]}}"#, "a JSON object"),
    ] {
        let error = Manifest::parse(document.as_bytes())
            .err()
            .ok_or("Read an array as an object")?;
        assert_eq!(error.code, "asset.invalid_manifest");
        assert!(error.message.contains(expected), "{error}");
    }
    Ok(())
}

#[test]
fn a_manifest_requires_version_one_and_objects_of_the_right_shape() {
    for document in [
        "{}",
        "null",
        "[]",
        "[1]",
        r#"{"schema_version":2}"#,
        r#"{"schema_version":"1"}"#,
        r#"{"schema_version":1} {}"#,
        r#"{"schema_version":1,"images":null}"#,
        r#"{"schema_version":1,"images":{"a":null}}"#,
        r#"{"schema_version":1,"clips":[]}"#,
        r#"{"schema_version":1,"sprites":{"a":{}}}"#,
        r#"{"schema_version":1,"fonts":{"a":["i",1,2,3]}}"#,
    ] {
        invalid_manifest(document.as_bytes());
    }
}

#[test]
fn a_bad_file_path_names_the_manifest() -> Checked {
    for section in ["images", "clips", "meshes"] {
        let document = format!(r#"{{"schema_version":1,"{section}":{{"a":"../x"}}}}"#);
        let error = Manifest::parse(document.as_bytes())
            .err()
            .ok_or("Accepted ../x")?;
        assert_eq!(error.code, "asset.invalid_path");
        assert_eq!(error.file.as_deref(), Some("assets.json"));
        assert!(error.message.contains("../x"));
    }
    Ok(())
}

#[test]
fn a_plain_manifest_is_read() -> Checked {
    let project = Project::new("manifest")?;
    let folder = Folder::new(&project.0)?;
    assert_eq!(Manifest::read(&folder)?, Manifest::default());
    assert_eq!(
        Manifest::parse(br#"{"schema_version":1}"#)?,
        Manifest::default()
    );
    fs::write(project.0.join("assets.json"), br#"{
        "schema_version":1,
        "images":{"hero":"art/hero.png","hero-copy":"art/hero.png"},
        "sprites":{"hero/run_2":{"image":"hero","x":0,"y":0,"width":16,"height":24,"frames":6,"pivot_x":8,"pivot_y":24,"units_per_pixel":0.0625}},
        "maps":{"level1":{"image":"hero","tile":16,"columns":4,"rows":1,"cells":[0,1,1,2],"units_per_pixel":0.0625}},
        "fonts":{"hero":{"image":"hero","cell_width":6,"cell_height":8,"columns":16}},
        "meshes":{"crate":"models/crate.glb"},
        "clips":{"jump":"sounds/jump.wav"}
    }"#)?;
    let manifest = Manifest::read(&folder)?;
    assert_eq!(manifest.images["hero"].as_str(), "art/hero.png");
    assert_eq!(manifest.images["hero-copy"], manifest.images["hero"]);
    assert_eq!(manifest.sprites["hero/run_2"].frames, 6);
    assert_eq!(manifest.maps["level1"].cells, [0, 1, 1, 2]);
    assert_eq!(manifest.fonts["hero"].cell_height, 8);
    assert_eq!(manifest.meshes["crate"].as_str(), "models/crate.glb");
    assert_eq!(manifest.clips["jump"].as_str(), "sounds/jump.wav");
    Ok(())
}

#[test]
fn a_folded_match_suggests_the_exact_file_on_disk() -> Checked {
    let project = Project::new("folded")?;
    fs::write(project.0.join("Straße.png"), b"image")?;
    let folder = Folder::new(&project.0)?;
    let error = folder
        .stamp(&ProjectPath::parse("STRASSE.png")?)
        .err()
        .ok_or("missed the spelling on disk")?;
    assert_eq!(error.code, "asset.missing_file");
    assert!(error.hint.contains("Straße.png"));
    Ok(())
}
