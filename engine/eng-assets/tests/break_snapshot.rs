use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use eng_assets::{AssetError, Folder, ProjectPath, Revision, Snapshot, Source, Stamp, Watch, load};
use serde_json::json;

type Checked<T = ()> = Result<T, Box<dyn std::error::Error>>;

const DOCUMENTS: [&str; 3] = ["game.toml", "scenes/a.scene.json", "prefabs/b.prefab.json"];
const FILES: [&str; 8] = [
    "assets.json",
    "art/hero.png",
    "models/crate.bin",
    "models/crate.gltf",
    "models/crate.png",
    "sounds/jump.wav",
    "scenes/a.scene.json",
    "prefabs/b.prefab.json",
];

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Checked<Self> {
        let root = std::env::temp_dir().join(format!(
            "marrow-break-snapshot-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let project = Self(root);
        for folder in ["art", "models", "sounds", "scenes", "prefabs"] {
            fs::create_dir_all(project.at(folder))?;
        }
        fs::write(project.at("game.toml"), "[bricks]\n")?;
        for name in FILES {
            project.write(name, 1)?;
        }
        Ok(project)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, version: u8) -> Checked {
        write(&self.0, name, version)
    }

    fn load(&self, source: &dyn Source) -> Result<Revision, AssetError> {
        let mut snapshot = Snapshot::new(source)?;
        let items = Self::gather(&mut snapshot)?;
        snapshot.seal(items)
    }

    fn gather(snapshot: &mut Snapshot<'_>) -> Result<eng_assets::Items, AssetError> {
        snapshot.read(&ProjectPath::parse(DOCUMENTS[0])?)?;
        let items = load(snapshot)?;
        for name in &DOCUMENTS[1..] {
            snapshot.read(&ProjectPath::parse(name)?)?;
        }
        Ok(items)
    }

    fn open(&self) -> Result<Revision, AssetError> {
        self.load(&Folder::new(&self.0)?)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn png(shade: u8) -> Checked<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(&[shade; 4])?;
    Ok(bytes)
}

fn content(name: &str, version: u8) -> Checked<Vec<u8>> {
    Ok(match name {
        "assets.json" => json!({
            "schema_version":1,
            "images":{"hero":"art/hero.png"},
            "meshes":{"crate":"models/crate.gltf"},
            "clips":{(if version == 1 { "jump" } else { "leap" }):"sounds/jump.wav"}
        })
        .to_string()
        .into_bytes(),
        "models/crate.gltf" => json!({
            "asset":{"version":"2.0","generator":version.to_string()},
            "buffers":[{"byteLength":72,"uri":"crate.bin"}],
            "bufferViews":[{"buffer":0,"byteLength":72,"byteStride":24}],
            "accessors":[
                {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
                {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"},
                {"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC2"}
            ],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"material":0}]}],
            "images":[{"uri":"crate.png"}],
            "textures":[{"source":0}],
            "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
            "nodes":[{"mesh":0}],
            "scenes":[{"nodes":[0]}]
        })
        .to_string()
        .into_bytes(),
        "models/crate.bin" => {
            let far = f32::from(version);
            [
                0.0, 0., 0., 0., 0., 1., far, 0., 0., 0., 0., 1., 0., far, 0., 0., 0., 1.,
            ]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect()
        }
        "sounds/jump.wav" => {
            let mut wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0".to_vec();
            wav.extend([version, 0]);
            wav
        }
        name if name.ends_with(".png") => png(version)?,
        _ => format!("{{\"version\":{version}}}").into_bytes(),
    })
}

fn write(root: &Path, name: &str, version: u8) -> Checked {
    let path = root.join(name);
    fs::write(&path, content(name, version)?)?;
    let day = Duration::from_secs(86_400);
    let then = UNIX_EPOCH + day * u32::from(version);
    Ok(fs::File::options()
        .append(true)
        .open(path)?
        .set_modified(then)?)
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Rewrite,
    Halve,
    Delete,
}

fn change(root: &Path, name: &str, how: Change) {
    let path = root.join(name);
    match how {
        Change::Rewrite => {
            let _ = write(root, name, 2);
        }
        Change::Halve => {
            if let Ok(bytes) = fs::read(&path) {
                let _ = fs::write(path, &bytes[..bytes.len() / 2]);
            }
        }
        Change::Delete => {
            let _ = fs::remove_file(path);
        }
    }
}

struct Meddled {
    folder: Folder,
    root: PathBuf,
    calls: AtomicUsize,
    at: usize,
    name: &'static str,
    how: Change,
}

impl Meddled {
    fn count(&self) {
        if self.calls.fetch_add(1, Ordering::Relaxed) + 1 == self.at {
            change(&self.root, self.name, self.how);
        }
    }
}

impl Source for Meddled {
    fn read(&self, path: &ProjectPath) -> Result<Vec<u8>, AssetError> {
        let bytes = Source::read(&self.folder, path);
        self.count();
        bytes
    }

    fn stamp(&self, path: &ProjectPath) -> Result<Option<Stamp>, AssetError> {
        let stamp = Source::stamp(&self.folder, path);
        self.count();
        stamp
    }

    fn list(&self, directory: &ProjectPath) -> Result<Vec<ProjectPath>, AssetError> {
        let list = Source::list(&self.folder, directory);
        self.count();
        list
    }
}

#[test]
fn a_change_after_any_question_never_gives_a_mixed_revision() -> Checked {
    let mut refused = BTreeMap::<&str, usize>::new();
    for name in FILES {
        for how in [Change::Rewrite, Change::Halve, Change::Delete] {
            for at in 1.. {
                let project = Project::new("mixed")?;
                let source = Meddled {
                    folder: Folder::new(&project.0)?,
                    root: project.0.clone(),
                    calls: AtomicUsize::new(0),
                    at,
                    name,
                    how,
                };
                let result = project.load(&source);
                let calls = source.calls.load(Ordering::Relaxed);
                if calls < at {
                    assert!(result.is_ok(), "{result:?}");
                    break;
                }
                let sealing = at + FILES.len() + 1 + 2 > calls;
                match result {
                    Ok(revision) if !sealing => {
                        for (path, bytes) in revision.files() {
                            assert_eq!(
                                fs::read(project.at(path.as_str()))?,
                                bytes.as_ref(),
                                "{how:?} {name} after question {at}: {path:?} is old"
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(error) => *refused.entry(error.code).or_default() += 1,
                }
            }
        }
    }
    assert!(refused.contains_key("asset.unstable"), "{refused:?}");
    Ok(())
}

#[test]
fn no_file_saved_in_part_is_ever_taken() -> Checked {
    let project = Project::new("parts")?;
    let whole = project.open()?;
    for (name, code) in [
        ("assets.json", "asset.invalid_manifest"),
        ("art/hero.png", "asset.invalid_data"),
        ("models/crate.bin", "asset.invalid_data"),
        ("models/crate.gltf", "asset.invalid_data"),
        ("models/crate.png", "asset.invalid_data"),
        ("sounds/jump.wav", "asset.invalid_data"),
    ] {
        let bytes = content(name, 1)?;
        for end in 0..bytes.len() {
            fs::write(project.at(name), &bytes[..end])?;
            assert_eq!(
                project.open().err().map(|error| error.code),
                Some(code),
                "{end} of {} bytes of {name}",
                bytes.len()
            );
        }
        project.write(name, 1)?;
    }
    assert_eq!(project.open()?.digest(), whole.digest());
    Ok(())
}

fn answers(watch: &mut Watch, count: usize) -> Result<Vec<bool>, AssetError> {
    (0..count).map(|_| watch.poll()).collect()
}

#[test]
fn a_scene_added_during_a_refused_load_is_noticed_by_the_next_watch() -> Checked {
    let project = Project::new("refused")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    let items = Project::gather(&mut snapshot)?;
    let asked = snapshot.asked().clone();
    fs::write(project.at("scenes/new.scene.json"), "{}")?;
    assert_eq!(
        snapshot.seal(items).err().map(|error| error.code),
        Some("asset.unstable")
    );
    let mut watch = Watch::new(Folder::new(&project.0)?, &asked)?;
    assert_eq!(
        answers(&mut watch, 4)?,
        [false, true, false, false],
        "the refused load is never tried again"
    );
    Ok(())
}

#[test]
fn a_scene_added_between_a_load_and_its_watch_is_noticed() -> Checked {
    let project = Project::new("between")?;
    let revision = project.open()?;
    fs::write(project.at("scenes/new.scene.json"), "{}")?;
    let mut watch = Watch::new(Folder::new(&project.0)?, revision.asked())?;
    assert_eq!(answers(&mut watch, 4)?, [false, true, false, false]);
    Ok(())
}

#[test]
fn an_edit_between_a_load_and_its_watch_is_noticed() -> Checked {
    for name in FILES {
        for how in [Change::Rewrite, Change::Halve, Change::Delete] {
            let project = Project::new("gap")?;
            let revision = project.open()?;
            change(&project.0, name, how);
            let mut watch = Watch::new(Folder::new(&project.0)?, revision.asked())?;
            assert_eq!(
                answers(&mut watch, 4)?,
                [false, true, false, false],
                "{how:?} {name}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_file_that_keeps_growing_is_not_reported_before_it_rests() -> Checked {
    let project = Project::new("growing")?;
    let revision = project.open()?;
    let mut watch = Watch::new(Folder::new(&project.0)?, revision.asked())?;
    let bytes = content("art/hero.png", 2)?;
    for end in 0..=bytes.len() {
        fs::write(project.at("art/hero.png"), &bytes[..end])?;
        assert!(!watch.poll()?, "reported after {end} bytes");
    }
    assert_eq!(answers(&mut watch, 2)?, [true, false]);
    Ok(())
}
