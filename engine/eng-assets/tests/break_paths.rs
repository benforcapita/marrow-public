use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;

use eng_assets::{AssetError, Folder, ProjectPath, Revision, Snapshot, Source, load};
use serde_json::{Value, json};

type Checked<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project {
    folder: PathBuf,
}

impl Project {
    fn new(tag: &str) -> Checked<Self> {
        let folder =
            std::env::temp_dir().join(format!("marrow-break-paths-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let project = Self { folder };
        fs::create_dir_all(project.at("art"))?;
        fs::create_dir_all(project.outside("art"))?;
        fs::write(project.at("game.toml"), "[bricks]\n")?;
        fs::write(project.at("art/hero.png"), pixel(1)?)?;
        fs::write(project.outside("art/hero.png"), pixel(2)?)?;
        project.images(json!({"hero":"art/hero.png"}))?;
        Ok(project)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.folder.join("game").join(name)
    }

    fn outside(&self, name: &str) -> PathBuf {
        self.folder.join("game-secrets").join(name)
    }

    fn images(&self, images: Value) -> Checked {
        let manifest = json!({"schema_version":1,"images":images});
        Ok(fs::write(self.at("assets.json"), manifest.to_string())?)
    }

    fn open(&self) -> Result<Revision, AssetError> {
        let folder = Folder::new(self.at("."))?;
        let mut snapshot = Snapshot::new(&folder)?;
        snapshot.read(&ProjectPath::parse("game.toml")?)?;
        let items = load(&mut snapshot)?;
        snapshot.seal(items)
    }

    fn refusal(&self) -> Option<&'static str> {
        self.open().err().map(|error| error.code)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn pixel(shade: u8) -> Checked<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(&[shade; 4])?;
    Ok(png)
}

#[test]
fn a_manifest_path_cannot_leave_the_project_by_its_text() -> Checked {
    let project = Project::new("text")?;
    let absolute = project.outside("art/hero.png").display().to_string();
    for path in [
        "../game-secrets/art/hero.png",
        "art/../../game-secrets/art/hero.png",
        "art/../art/hero.png",
        absolute.as_str(),
        "//art/hero.png",
        "art\\hero.png",
        "..\\game-secrets\\art\\hero.png",
        "C:/art/hero.png",
        "C:art/hero.png",
        "file:art/hero.png",
        "art/%68ero.png",
        "art/./hero.png",
        "art//hero.png",
        "art/hero.png/",
        "art/hero.png\0.txt",
        "",
        ".",
        "..",
    ] {
        for section in ["images", "meshes", "clips"] {
            let manifest = json!({"schema_version":1,section:{"hero":path}});
            fs::write(project.at("assets.json"), manifest.to_string())?;
            let refused = project
                .open()
                .err()
                .ok_or_else(|| format!("took {path:?}"))?;
            assert_eq!(
                (refused.code, refused.file.as_deref()),
                ("asset.invalid_path", Some("assets.json")),
                "{section} {path:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn no_link_out_of_the_project_is_followed() -> Checked {
    let project = Project::new("links")?;
    fs::remove_file(project.at("art/hero.png"))?;
    symlink(project.outside("art/hero.png"), project.at("art/hero.png"))?;
    assert_eq!(project.refusal(), Some("asset.invalid_path"));

    fs::remove_file(project.at("art/hero.png"))?;
    symlink("../../game-secrets/art/hero.png", project.at("art/step"))?;
    symlink("step", project.at("art/hero.png"))?;
    assert_eq!(project.refusal(), Some("asset.invalid_path"));

    fs::remove_dir_all(project.at("art"))?;
    symlink(project.outside("art"), project.at("art"))?;
    assert_eq!(project.refusal(), Some("asset.invalid_path"));

    let folder = Folder::new(project.at("."))?;
    let hero = ProjectPath::parse("art/hero.png")?;
    assert_eq!(
        Source::stamp(&folder, &hero).map_err(|error| error.code),
        Err("asset.invalid_path")
    );
    assert_eq!(
        Source::read(&folder, &hero).map_err(|error| error.code),
        Err("asset.invalid_path")
    );
    assert_eq!(
        Source::list(&folder, &ProjectPath::parse("art")?).map_err(|error| error.code),
        Err("asset.invalid_path")
    );
    Ok(())
}

#[test]
fn the_manifest_and_the_scene_folders_cannot_be_links_out_of_the_project() -> Checked {
    for name in ["assets.json", "scenes", "prefabs"] {
        let project = Project::new(&format!("link-{}", name.trim_end_matches(".json")))?;
        fs::create_dir_all(project.outside("scenes"))?;
        fs::create_dir_all(project.outside("prefabs"))?;
        fs::write(
            project.outside("assets.json"),
            json!({"schema_version":1}).to_string(),
        )?;
        let _ = fs::remove_file(project.at(name));
        symlink(project.outside(name), project.at(name))?;
        assert_eq!(project.refusal(), Some("asset.invalid_path"), "{name}");
    }
    Ok(())
}

#[test]
fn a_folder_whose_name_starts_like_the_project_is_outside() -> Checked {
    let project = Project::new("prefix")?;
    fs::create_dir_all(project.at("scenes"))?;
    symlink(project.outside("art"), project.at("scenes/more"))?;
    assert_eq!(project.refusal(), Some("asset.invalid_path"));
    Ok(())
}

#[test]
fn links_that_go_in_circles_end_in_an_error_or_a_list() -> Checked {
    let project = Project::new("circles")?;
    fs::create_dir_all(project.at("scenes/inner"))?;
    fs::write(project.at("scenes/inner/a.scene.json"), "{}")?;
    symlink("..", project.at("scenes/inner/up"))?;
    let folder = Folder::new(project.at("."))?;
    let listed = Source::list(&folder, &ProjectPath::parse("scenes")?)?;
    assert_eq!(listed.len(), 1, "{listed:?}");
    symlink("loop", project.at("scenes/loop"))?;
    assert!(
        project
            .refusal()
            .is_some_and(|code| matches!(code, "io.failed" | "asset.invalid_path")),
        "{:?}",
        project.refusal()
    );
    Ok(())
}

#[test]
fn a_scene_folder_keeps_its_own_name_when_a_link_also_reaches_it() -> Checked {
    let project = Project::new("alias")?;
    fs::create_dir_all(project.at("scenes/a"))?;
    fs::write(project.at("scenes/a/one.scene.json"), "{}")?;
    let folder = Folder::new(project.at("."))?;
    let scenes = ProjectPath::parse("scenes")?;
    let before = Source::list(&folder, &scenes)?;
    symlink("a", project.at("scenes/b"))?;
    let after = Source::list(&folder, &scenes)?;
    assert!(
        before.iter().all(|path| after.contains(path)),
        "{before:?} became {after:?}"
    );
    Ok(())
}

#[test]
fn a_pipe_or_a_folder_in_place_of_a_file_is_refused_without_waiting() -> Checked {
    let project = Project::new("pipe")?;
    let hero = project.at("art/hero.png");
    fs::remove_file(&hero)?;
    assert!(Command::new("mkfifo").arg(&hero).status()?.success());
    assert_eq!(project.refusal(), Some("asset.invalid_path"));
    fs::remove_file(&hero)?;
    fs::create_dir(&hero)?;
    assert_eq!(project.refusal(), Some("asset.invalid_path"));
    Ok(())
}

#[test]
fn a_name_on_disk_must_match_in_every_letter_of_every_part() -> Checked {
    let project = Project::new("case")?;
    for path in [
        "Art/hero.png",
        "art/Hero.png",
        "ART/HERO.PNG",
        "art/hero.PNG",
    ] {
        project.images(json!({"hero":path}))?;
        let refused = project.open().err().ok_or_else(|| format!("took {path}"))?;
        assert_eq!(refused.code, "asset.missing_file", "{path}");
        assert!(
            refused.hint.contains("\"art\"") || refused.hint.contains("\"hero.png\""),
            "{path}: {}",
            refused.hint
        );
    }
    Ok(())
}

#[test]
fn a_name_in_another_normalisation_is_missing() -> Checked {
    let project = Project::new("normal")?;
    fs::write(project.at("art/\u{e9}.png"), pixel(3)?)?;
    project.images(json!({"hero":"art/e\u{301}.png"}))?;
    assert_eq!(project.refusal(), Some("asset.missing_file"));
    project.images(json!({"hero":"art/\u{e9}.png"}))?;
    assert_eq!(project.refusal(), None);
    Ok(())
}

#[test]
fn two_paths_that_differ_only_in_letter_case_are_refused_in_every_alphabet() -> Checked {
    for (tag, first, second) in [
        ("latin", "art/hero.png", "art/HERO.png"),
        ("accent", "art/\u{e9}t\u{e9}.png", "art/\u{c9}T\u{c9}.png"),
        (
            "cyrillic",
            "art/\u{433}\u{435}.png",
            "art/\u{413}\u{415}.png",
        ),
        (
            "greek",
            "\u{3bf}\u{3b4}\u{3cc}\u{3c3}/hero.png",
            "\u{39f}\u{394}\u{38c}\u{3a3}/hero.png",
        ),
    ] {
        let project = Project::new(&format!("alphabet-{tag}"))?;
        for path in [first, second] {
            let file = project.at(path);
            fs::create_dir_all(file.parent().ok_or("no folder")?)?;
            fs::write(file, pixel(4)?)?;
        }
        project.images(json!({"one":first,"two":second}))?;
        assert_eq!(project.refusal(), Some("asset.duplicate_path"), "{tag}");
    }
    Ok(())
}

#[test]
fn a_control_character_in_a_name_stays_escaped_in_every_message() -> Checked {
    let project = Project::new("control")?;
    for name in ["art/a\nb.png", "art/a\u{1b}[2Jb.png", "art/\u{202e}gnp.png"] {
        project.images(json!({"hero":name}))?;
        let refused = project.open().err().ok_or("took a missing file")?;
        assert_eq!(refused.code, "asset.missing_file");
        let line = serde_json::to_string(&refused)?;
        assert!(!line.contains(['\n', '\u{1b}']), "{line}");
    }
    Ok(())
}

#[test]
fn a_project_of_very_many_images_loads() -> Checked {
    let project = Project::new("many")?;
    let count = 1_500;
    let images: serde_json::Map<String, Value> = (0..count)
        .map(|index| (format!("i{index}"), json!(format!("art/{index}.png"))))
        .collect();
    let png = pixel(5)?;
    for index in 0..count {
        fs::write(project.at(&format!("art/{index}.png")), &png)?;
    }
    project.images(Value::Object(images))?;
    let revision = project.open()?;
    assert_eq!(revision.files().len(), count + 2);
    Ok(())
}

#[test]
fn a_name_that_is_not_utf_8_is_refused_under_scenes_and_ignored_in_art() -> Checked {
    let project = Project::new("not-utf-8")?;
    let broken = OsStr::from_bytes(b"her\xff.png");
    fs::write(project.at("art").join(broken), pixel(3)?)?;
    assert_eq!(project.refusal(), None);
    fs::create_dir_all(project.at("scenes"))?;
    let scene = project
        .at("scenes")
        .join(OsStr::from_bytes(b"\xff.scene.json"));
    fs::write(&scene, "{}")?;
    assert_eq!(project.refusal(), Some("asset.invalid_path"));
    fs::remove_file(scene)?;
    assert_eq!(project.refusal(), None);
    Ok(())
}
