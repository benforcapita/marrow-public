use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use eng_assets::{Folder, ProjectPath, Snapshot, load};
use eng_control::capture::Picture;
use eng_control::sha256::hex_digest;
use eng_control::{
    EngineError, ErrorClass, Request, SessionHandle, assets, command_input_schema,
    dispatch_offline, png,
};
use eng_scene::{FieldSpec, KindSchema, SceneError, SceneFieldType, TypeRegistry};
use serde_json::{Value, json};

type Test = Result<(), Box<dyn std::error::Error>>;

const ARENA: &str = "scenes/arena.scene.json";
const SQUAD: &str = "prefabs/squad.prefab.json";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(label: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let root =
            std::env::temp_dir().join(format!("marrow-assets-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = Self(root);
        project.write("game.toml", "[bricks]\n")?;
        project.write(
            "assets.json",
            json!({
                "schema_version": 1,
                "images": { "hero": "art/hero.png" },
                "sprites": { "hero/run": {
                    "image": "hero", "x": 0, "y": 0, "width": 3, "height": 4, "frames": 2,
                    "pivot_x": 1, "pivot_y": 4, "units_per_pixel": 0.5
                } }
            })
            .to_string(),
        )?;
        project.write("art/hero.png", picture(255))?;
        project.write(
            ARENA,
            r#"{"schema_version":1,"prefabs":[{"id":"one","prefab":"prefabs/squad.prefab.json"}]}"#,
        )?;
        project.write(
            SQUAD,
            r#"{"schema_version":1,"entities":[{"id":"lead","kind":"actor","values":{"art":"hero/run"}}]}"#,
        )?;
        Ok(project)
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) -> std::io::Result<()> {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap_or(&self.0))?;
        fs::write(path, bytes)
    }
}

fn picture(shade: u8) -> Vec<u8> {
    png::encode(&Picture {
        width: 10,
        height: 10,
        rgba: vec![shade; 400],
    })
}

fn ask(command: &str, params: Value) -> Result<Value, EngineError> {
    dispatch_offline(&Request::new(command, params))
}

fn list(project: &Path) -> Result<Value, EngineError> {
    ask("asset.list", json!({ "path": project }))
}

fn item(listing: &Value, kind: &str, id: &str) -> Value {
    listing["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["kind"] == kind && item["id"] == id)
        .cloned()
        .unwrap_or_default()
}

fn pack(project: &Path, out: &Path) -> Result<Value, EngineError> {
    ask("asset.pack", json!({ "path": project, "out": out }))
}

fn list_pack(pack: &Path) -> Result<Value, EngineError> {
    ask("asset.list", json!({ "pack": pack }))
}

fn refusal(result: Result<Value, EngineError>) -> Result<EngineError, String> {
    match result {
        Ok(answer) => Err(format!("accepted: {answer}")),
        Err(error) if error.hint.is_empty() => Err(format!("no hint: {error}")),
        Err(error) => Ok(error),
    }
}

fn paths(listing: &Value) -> Vec<&str> {
    listing["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file["path"].as_str())
        .collect()
}

#[test]
fn listing_shows_who_uses_what() -> Test {
    let project = Project::new("uses")?;
    let listing = list(&project.0)?;
    let hero = item(&listing, "image", "hero");
    assert_eq!(hero["used_by"], json!(["sprite:hero/run"]));
    let out = project.0.join("game.pack");
    pack(&project.0, &out)?;
    let size = |path: &str| fs::read(project.0.join(path)).map(|bytes| bytes.len());
    let digest = |path: &str| fs::read(project.0.join(path)).map(|bytes| hex_digest(&bytes));
    assert_eq!(
        listing,
        json!({
            "digest": digest("game.pack")?,
            "items": [
                {
                    "kind": "image", "id": "hero", "file": "art/hero.png",
                    "bytes": size("art/hero.png")?, "sha256": digest("art/hero.png")?,
                    "uses": [], "used_by": ["sprite:hero/run"]
                },
                { "kind": "sprite", "id": "hero/run", "uses": ["image:hero"], "used_by": [] }
            ],
            "files": [
                { "path": SQUAD, "bytes": size(SQUAD)?, "sha256": digest(SQUAD)?, "uses": [] },
                { "path": ARENA, "bytes": size(ARENA)?, "sha256": digest(ARENA)?, "uses": [SQUAD] }
            ]
        })
    );
    Ok(())
}

#[test]
fn a_project_without_content_lists_nothing() -> Test {
    let project = Project::new("bare")?;
    for path in ["assets.json", ARENA, SQUAD] {
        fs::remove_file(project.0.join(path))?;
    }
    let listing = list(&project.0)?;
    assert_eq!(
        (&listing["items"], &listing["files"]),
        (&json!([]), &json!([]))
    );
    Ok(())
}

#[test]
fn check_reports_a_broken_image() -> Test {
    let project = Project::new("broken")?;
    let check = || ask("check", json!({ "path": project.0 }));
    assert_eq!(check()?["ok"], true);
    project.write("art/hero.png", "not a picture")?;
    for result in [check(), list(&project.0)] {
        let error = refusal(result)?;
        assert_eq!(error.code, "asset.invalid_data");
        assert_eq!(error.class(), ErrorClass::Project);
        assert_eq!(error.file(), Some("art/hero.png"));
    }
    project.write(
        "assets.json",
        "{\n\"schema_version\": 1,\n\"pictures\": {}\n}",
    )?;
    let error = refusal(check())?;
    assert_eq!(
        (error.code.as_str(), error.file(), error.line()),
        ("asset.invalid_manifest", Some("assets.json"), Some(3))
    );
    Ok(())
}

#[test]
fn a_folder_without_a_readable_game_toml_is_refused() -> Test {
    let project = Project::new("manifest")?;
    project.write("game.toml", b"[bricks]\n# \xff\n")?;
    let error = refusal(list(&project.0))?;
    assert_eq!(
        (error.code.as_str(), error.file(), error.line()),
        ("brick.invalid_manifest", Some("game.toml"), Some(2))
    );
    project.write("game.toml", "[bricks]\nwrong = [\n")?;
    let error = refusal(list(&project.0))?;
    assert_eq!(
        (error.code.as_str(), error.file()),
        ("brick.invalid_manifest", Some("game.toml"))
    );
    fs::remove_file(project.0.join("game.toml"))?;
    for result in [
        list(&project.0),
        pack(&project.0, &project.0.join("a.pack")),
    ] {
        assert_eq!(refusal(result)?.code, "project.not_found");
    }
    Ok(())
}

#[test]
fn a_pack_names_its_digest_and_size() -> Test {
    let project = Project::new("pack")?;
    let out = project.0.join("game.pack");
    let answer = pack(&project.0, &out)?;
    let bytes = fs::read(&out)?;
    assert_eq!(
        answer,
        json!({ "path": out, "digest": hex_digest(&bytes), "files": 5, "bytes": bytes.len() })
    );
    Ok(())
}

#[test]
fn a_pack_cannot_replace_a_project_source() -> Test {
    let project = Project::new("source")?;
    let check = |name: &str| -> Test {
        let out = project.0.join(name);
        let before = fs::read(&out)?;
        let result = pack(&project.0, &out);
        assert!(fs::read(&out)? == before, "pack replaced {name}");
        let error = refusal(result)?;
        assert_eq!(error.code, "asset.invalid_args");
        assert_eq!(error.class(), ErrorClass::Usage);
        assert_eq!(error.file(), out.to_str());
        assert!(error.message.contains("project source"), "{error}");
        Ok(())
    };
    for name in ["assets.json", ARENA, "art/../game.toml", "art/hero.png"] {
        check(name)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        symlink("assets.json", project.0.join("alias.pack"))?;
        check("alias.pack")?;
        fs::hard_link(project.0.join(ARENA), project.0.join("scene.pack"))?;
        check("scene.pack")?;
        fs::rename(
            project.0.join("art/hero.png"),
            project.0.join("original.png"),
        )?;
        symlink("../original.png", project.0.join("art/hero.png"))?;
        check("original.png")?;
    }
    let outside = Project::new("destination")?;
    for out in [project.0.join("game.pack"), outside.0.join("game.pack")] {
        let packed = pack(&project.0, &out)?;
        assert_eq!(list_pack(&out)?["digest"], packed["digest"]);
    }
    Ok(())
}

#[test]
fn a_pack_cannot_replace_a_brick_manifest() -> Test {
    let project = Project::new("brick-manifest")?;
    let name = "bricks/example/brick.toml";
    let manifest = b"name = 'example'\nversion = '0.1.0'\n";
    project.write(name, manifest)?;
    let out = project.0.join(name);
    let result = pack(&project.0, &out);
    assert!(fs::read(&out)? == manifest, "pack replaced {name}");
    let error = refusal(result)?;
    assert_eq!(error.code, "asset.invalid_args");
    assert_eq!(error.class(), ErrorClass::Usage);
    assert_eq!(error.file(), out.to_str());
    Ok(())
}

#[test]
fn a_pack_cannot_replace_a_file_without_the_complete_magic() -> Test {
    let project = Project::new("non-pack")?;
    let out = project.0.join("existing.pack");
    for bytes in ["", "MARROWP", "MARROWPX", "old contents"] {
        fs::write(&out, bytes)?;
        let error = refusal(pack(&project.0, &out))?;
        assert_eq!(error.code, "asset.invalid_args");
        assert_eq!(fs::read(&out)?, bytes.as_bytes());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_pack_leaves_dangling_and_live_symlinks_intact() -> Test {
    let project = Project::new("pack-link")?;
    let target = project.0.join("target.pack");
    let out = project.0.join("alias.pack");
    std::os::unix::fs::symlink(&target, &out)?;
    assert_eq!(refusal(pack(&project.0, &out))?.code, "asset.invalid_args");
    assert_eq!(fs::read_link(&out)?, target);
    assert!(!target.exists());
    pack(&project.0, &target)?;
    assert_eq!(refusal(pack(&project.0, &out))?.code, "asset.invalid_args");
    assert_eq!(fs::read_link(&out)?, target);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_pack_refuses_a_pipe_without_waiting_for_a_writer() -> Test {
    use std::io::Write;
    use std::os::unix::fs::FileTypeExt;
    use std::process::Command;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    let project = Project::new("pack-pipe")?;
    let out = project.0.join("pipe.pack");
    assert!(Command::new("mkfifo").arg(&out).status()?.success());
    let (send, receive) = mpsc::channel();
    std::thread::scope(|scope| -> Test {
        let worker = scope.spawn(|| send.send(pack(&project.0, &out)));
        let result = receive.recv_timeout(Duration::from_secs(1));
        if let Err(RecvTimeoutError::Timeout) = result {
            let mut writer = fs::OpenOptions::new().read(true).write(true).open(&out)?;
            writer.write_all(b"notapack")?;
            worker.join().map_err(|_payload| "pack worker failed")??;
            return Err("asset.pack waited for a pipe writer".into());
        }
        assert_eq!(refusal(result?)?.code, "asset.invalid_args");
        Ok(())
    })?;
    assert!(out.symlink_metadata()?.file_type().is_fifo());
    Ok(())
}

#[test]
fn packing_creates_a_new_file_and_replaces_an_existing_pack() -> Test {
    let project = Project::new("outputs")?;
    let new = project.0.join("new.pack");
    let existing = project.0.join("existing.pack");
    pack(&project.0, &existing)?;
    project.write("art/hero.png", picture(7))?;
    let magic = project.0.join("magic.pack");
    fs::write(&magic, b"MARROWPK")?;
    let expected = list(&project.0)?;
    for out in [new, existing, magic] {
        pack(&project.0, &out)?;
        assert_eq!(list_pack(&out)?, expected);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_pack_output_with_a_symlink_loop_is_not_treated_as_missing() -> Test {
    let project = Project::new("output-loop")?;
    let out = project.0.join("loop.pack");
    std::os::unix::fs::symlink("loop.pack", &out)?;
    let result = pack(&project.0, &out);
    assert!(out.is_symlink());
    let error = refusal(result)?;
    assert_eq!(
        (error.code.as_str(), error.class()),
        ("io.failed", ErrorClass::Io)
    );
    assert_eq!(error.file(), out.to_str());
    Ok(())
}

#[test]
fn a_pack_cannot_truncate_a_source_through_its_temporary_file() -> Test {
    let project = Project::new("part")?;
    let manifest = project.0.join("assets.json");
    let before = fs::read(&manifest)?;
    let part = project.0.join(format!("game.{}.part", std::process::id()));
    fs::hard_link(&manifest, &part)?;
    let out = project.0.join("game.pack");
    let result = pack(&project.0, &out);
    assert!(fs::read(&manifest)? == before, "pack truncated assets.json");
    assert_eq!(fs::read(&part)?, before);
    assert_eq!(refusal(result)?.code, "io.failed");
    assert!(!out.exists());
    Ok(())
}

#[test]
fn a_failed_pack_keeps_the_old_file() -> Test {
    let project = Project::new("keep")?;
    let out = project.0.join("game.pack");
    pack(&project.0, &out)?;
    let old = fs::read(&out)?;
    let hero = project.0.join("art/hero.png");
    let good = fs::read(&hero)?;
    fs::write(&hero, "not a picture")?;
    assert_eq!(refusal(pack(&project.0, &out))?.code, "asset.invalid_data");
    assert_eq!(fs::read(&out)?, old);

    fs::write(&hero, good)?;
    let held = project.0.join("held");
    fs::create_dir(&held)?;
    let error = refusal(pack(&project.0, &held))?;
    assert_eq!(
        (error.code.as_str(), error.class()),
        ("io.failed", ErrorClass::Io)
    );
    assert_eq!(error.file(), held.to_str());
    let parts = fs::read_dir(&project.0)?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|name| name == "part"));
    assert_eq!(parts.count(), 0);
    Ok(())
}

#[test]
fn a_new_pack_never_overwrites_the_bytes_a_reader_has_open() -> Test {
    let project = Project::new("atomic")?;
    let (out, reader) = (project.0.join("game.pack"), project.0.join("reader.pack"));
    pack(&project.0, &out)?;
    fs::hard_link(&out, &reader)?;
    let old = fs::read(&out)?;
    project.write("art/hero.png", picture(7))?;
    pack(&project.0, &out)?;
    assert_eq!(fs::read(&reader)?, old);
    assert_ne!(fs::read(&out)?, old);
    Ok(())
}

#[test]
fn loose_and_packed_list_alike() -> Test {
    let project = Project::new("alike")?;
    let out = project.0.join("game.pack");
    let packed = pack(&project.0, &out)?;
    let loose = list(&project.0)?;
    assert_eq!(loose["digest"], hex_digest(&fs::read(&out)?));
    assert_eq!(loose["digest"], packed["digest"]);
    assert_eq!(list_pack(&out)?, loose);
    Ok(())
}

#[test]
fn a_scene_path_with_backslashes_finds_the_packed_prefab() -> Test {
    let project = Project::new("backslash")?;
    project.write(
        "game.toml",
        "start_scene = '.\\levels\\\\first.scene.json'\n[bricks]\n",
    )?;
    project.write(
        "levels/first.scene.json",
        r#"{"schema_version":1,"prefabs":[{"id":"one","prefab":".\\prefabs\\squad.prefab.json"}]}"#,
    )?;
    let out = project.0.join("game.pack");
    pack(&project.0, &out)?;
    let listing = list_pack(&out)?;
    assert_eq!(paths(&listing), ["levels/first.scene.json", SQUAD, ARENA]);
    assert_eq!(listing["files"][0]["uses"], json!([SQUAD]));
    assert_eq!(listing, list(&project.0)?);
    Ok(())
}

#[test]
fn a_prefab_outside_prefabs_is_packed() -> Test {
    let project = Project::new("outside")?;
    let far = "units/far.prefab.json";
    project.write(
        SQUAD,
        r#"{"schema_version":1,"prefabs":[{"id":"far","prefab":"units/far.prefab.json"}]}"#,
    )?;
    project.write(far, r#"{"schema_version":1}"#)?;
    project.write("units/unused.prefab.json", r#"{"schema_version":1}"#)?;
    let out = project.0.join("game.pack");
    pack(&project.0, &out)?;
    let listing = list_pack(&out)?;
    assert_eq!(paths(&listing), [SQUAD, ARENA, far]);
    assert_eq!(listing["files"][0]["uses"], json!([far]));
    assert_eq!(listing["files"][1]["uses"], json!([SQUAD]));
    Ok(())
}

#[test]
fn listing_a_folder_and_a_pack_at_once_is_refused() -> Test {
    for (command, params) in [
        ("asset.list", json!({ "path": ".", "pack": "game.pack" })),
        ("asset.list", json!({ "out": "game.pack" })),
        ("asset.list", json!({ "path": null })),
        ("asset.list", json!({ "pack": 1 })),
        ("asset.list", json!({ "path": "" })),
        ("asset.list", json!({ "pack": "" })),
        ("asset.list", json!([])),
        ("asset.pack", json!({})),
        ("asset.pack", json!({ "out": "" })),
        ("asset.pack", json!({ "out": null })),
        ("asset.pack", json!({ "out": "a.pack", "path": "" })),
        ("asset.pack", json!({ "out": "a.pack", "pack": "b.pack" })),
        ("asset.pack", json!(null)),
    ] {
        let error = refusal(ask(command, params.clone()))?;
        assert_eq!(error.code, "asset.invalid_args", "{command} {params}");
        assert_eq!(error.class(), ErrorClass::Usage, "{command} {params}");
    }
    Ok(())
}

#[test]
fn an_oversized_pack_is_refused_before_reading_the_header() -> Test {
    let project = Project::new("oversized")?;
    let out = project.0.join("oversized.pack");
    fs::File::create(&out)?.set_len((1 << 30) + (16 << 20) + 20 + 1)?;
    let error = refusal(list_pack(&out))?;
    assert_eq!(error.code, "asset.invalid_pack");
    assert_eq!(error.file(), out.to_str());
    assert!(error.message.contains("exceeds"), "{error}");
    Ok(())
}

#[test]
fn a_bad_pack_is_named() -> Test {
    let project = Project::new("bad-pack")?;
    let out = project.0.join("game.pack");
    let error = refusal(list_pack(&out))?;
    assert_eq!(
        (error.code.as_str(), error.class()),
        ("io.failed", ErrorClass::Io)
    );
    assert_eq!(error.file(), out.to_str());

    fs::write(&out, "not a pack")?;
    let error = refusal(list_pack(&out))?;
    assert_eq!(error.code, "asset.invalid_pack");
    assert_eq!(error.file(), out.to_str());

    project.write("notes.txt", "nothing reads this")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    for path in ["game.toml", ARENA, SQUAD, "notes.txt"] {
        snapshot.read(&ProjectPath::parse(path)?)?;
    }
    let items = load(&mut snapshot)?;
    fs::write(&out, snapshot.seal(items)?.pack())?;
    let error = refusal(list_pack(&out))?;
    assert_eq!(
        (error.code.as_str(), error.file()),
        ("asset.invalid_pack", Some("notes.txt"))
    );
    Ok(())
}

#[test]
fn a_wrong_prefab_reference_names_the_scene() -> Test {
    let project = Project::new("reference")?;
    for (prefab, code, hint) in [
        ("prefabs/gone.prefab.json", "scene.prefab_not_found", ""),
        (
            "prefabs/Squad.prefab.json",
            "scene.prefab_not_found",
            "squad.prefab.json",
        ),
        (
            "units/Far.prefab.json",
            "scene.prefab_not_found",
            "far.prefab.json",
        ),
        ("units/50%.prefab.json", "scene.invalid_format", "percent"),
    ] {
        project.write("units/far.prefab.json", r#"{"schema_version":1}"#)?;
        project.write(
            ARENA,
            json!({ "schema_version": 1, "prefabs": [{ "id": "one", "prefab": prefab }] })
                .to_string(),
        )?;
        let error = refusal(list(&project.0))?;
        assert_eq!(error.code, code, "{error}");
        assert_eq!(error.class(), ErrorClass::Project, "{error}");
        assert!(error.message.contains(prefab), "{error}");
        assert!(error.hint.contains(hint), "{error}");
        if code != "asset.duplicate_path" {
            assert_eq!(error.file(), Some(ARENA), "{error}");
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn links_that_cannot_be_followed_are_refused() -> Test {
    use std::os::unix::fs::symlink;

    let project = Project::new("links")?;
    let link = project.0.join("scenes/broken.scene.json");
    symlink("nowhere", &link)?;
    let error = refusal(list(&project.0))?;
    assert_eq!(
        (error.code.as_str(), error.file()),
        ("scene.invalid_format", Some("scenes/broken.scene.json"))
    );
    fs::remove_file(link)?;

    let endless = "units/endless.prefab.json";
    fs::create_dir(project.0.join("units"))?;
    symlink("endless.prefab.json", project.0.join(endless))?;
    project.write(
        ARENA,
        r#"{"schema_version":1,"prefabs":[{"id":"one","prefab":"units/endless.prefab.json"}]}"#,
    )?;
    let error = refusal(list(&project.0))?;
    assert_eq!(
        (error.code.as_str(), error.class()),
        ("io.failed", ErrorClass::Io)
    );
    assert_eq!(error.file(), Some(endless));

    let hero = project.0.join("art/hero.png");
    fs::remove_file(&hero)?;
    symlink("hero.png", &hero)?;
    let error = refusal(list(&project.0))?;
    assert_eq!(
        (error.code.as_str(), error.class()),
        ("io.failed", ErrorClass::Io)
    );
    assert_eq!(error.file(), Some("art/hero.png"));
    Ok(())
}

const KINDS: [(&str, &str); 6] = [
    ("clip", "jump"),
    ("font", "small"),
    ("image", "hero"),
    ("map", "level1"),
    ("mesh", "crate"),
    ("sprite", "hero/run"),
];

fn registry() -> Result<TypeRegistry, SceneError> {
    let fields = KINDS.map(|(kind, _)| {
        let field = FieldSpec {
            name: kind.into(),
            field_type: SceneFieldType::String,
            optional: true,
            default: None,
            target_kind: None,
            asset: Some(kind.into()),
        };
        (kind.into(), field)
    });
    let mut registry = TypeRegistry::new();
    registry.register(
        KindSchema {
            name: "actor".into(),
            fields: BTreeMap::from(fields),
        },
        |_| Ok(()),
        |_| BTreeMap::new(),
    )?;
    Ok(registry)
}

fn full_project(label: &str) -> Result<Project, Box<dyn std::error::Error>> {
    let project = Project::new(label)?;
    let corners: [f32; 18] = [
        0., 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1.,
    ];
    project.write(
        "models/crate.bin",
        corners
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>(),
    )?;
    project.write("models/crate.png", picture(9))?;
    project.write(
        "models/crate.gltf",
        json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": 72, "uri": "crate.bin" }],
            "bufferViews": [{ "buffer": 0, "byteLength": 72, "byteStride": 24 }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
                { "bufferView": 0, "byteOffset": 12, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 0, "byteOffset": 12, "componentType": 5126, "count": 3, "type": "VEC2" }
            ],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 }, "material": 0 }] }],
            "images": [{ "uri": "crate.png" }],
            "textures": [{ "source": 0 }],
            "materials": [{ "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } } }],
            "nodes": [{ "mesh": 0 }],
            "scenes": [{ "nodes": [0] }]
        })
        .to_string(),
    )?;
    project.write("sounds/jump.wav", b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\x05\0")?;
    let mut manifest: Value = serde_json::from_slice(&fs::read(project.0.join("assets.json"))?)?;
    manifest["maps"] = json!({ "level1": {
        "image": "hero", "tile": 2, "columns": 2, "rows": 1, "cells": [1, 2], "units_per_pixel": 1
    } });
    manifest["fonts"] = json!({ "small": {
        "image": "hero", "cell_width": 1, "cell_height": 1, "columns": 10
    } });
    manifest["meshes"] = json!({ "crate": "models/crate.gltf" });
    manifest["clips"] = json!({ "jump": "sounds/jump.wav" });
    project.write("assets.json", manifest.to_string())?;
    project.write(SQUAD, squad(&KINDS))?;
    Ok(project)
}

fn squad(values: &[(&str, &str)]) -> String {
    let values: BTreeMap<_, _> = values.iter().copied().collect();
    json!({
        "schema_version": 1,
        "entities": [{ "id": "lead", "kind": "actor", "values": values }]
    })
    .to_string()
}

#[test]
fn a_typed_listing_shows_the_items_of_each_scene() -> Test {
    let project = full_project("typed")?;
    let folder = Folder::new(&project.0)?;
    let listing = assets::Project::open(&folder, Some(&registry()?))?.listing();
    let names = KINDS.map(|(kind, id)| format!("{kind}:{id}"));
    assert_eq!(listing["files"][0]["uses"], json!(names));
    let mut scene_uses = names.to_vec();
    scene_uses.insert(4, SQUAD.into());
    scene_uses.sort();
    assert_eq!(listing["files"][1]["uses"], json!(scene_uses));
    for (kind, id) in KINDS {
        let used_by = item(&listing, kind, id)["used_by"].clone();
        let users: Vec<String> = serde_json::from_value(used_by)?;
        for user in [SQUAD, ARENA] {
            assert!(users.iter().any(|name| name == user), "{kind}: {users:?}");
        }
    }
    let texture = item(&listing, "image", "crate#texture");
    assert_eq!(
        texture,
        json!({ "kind": "image", "id": "crate#texture", "uses": [], "used_by": ["mesh:crate"] })
    );
    assert_eq!(
        item(&listing, "mesh", "crate")["uses"],
        json!([
            "image:crate#texture",
            "models/crate.bin",
            "models/crate.png"
        ])
    );
    assert_eq!(paths(&listing), [SQUAD, ARENA]);

    let stock = list(&project.0)?;
    assert_eq!(stock["files"][1]["uses"], json!([SQUAD]));
    assert_eq!(item(&stock, "clip", "jump")["used_by"], json!([]));
    Ok(())
}

#[test]
fn a_typed_check_refuses_a_name_that_the_content_lacks() -> Test {
    let project = full_project("names")?;
    let registry = registry()?;
    let check = || eng_control::check_project_with_registry(&project.0, &registry);
    assert_eq!(check()?["ok"], true);
    for (kind, _) in KINDS {
        project.write(SQUAD, squad(&[(kind, "absent")]))?;
        let error = refusal(check())?;
        assert_eq!(error.code, "asset.missing_reference", "{kind}");
        assert_eq!(error.class(), ErrorClass::Project, "{kind}");
        assert_eq!(error.file(), Some(SQUAD), "{kind}");
        assert_eq!(ask("check", json!({ "path": project.0 }))?["ok"], true);
    }
    Ok(())
}

#[test]
fn a_live_session_lists_and_packs_projects() -> Test {
    let project = Project::new("live")?;
    let out = project.0.join("game.pack");
    let session = SessionHandle::start_empty()?;
    let live = |command: &str, params| session.dispatch(&Request::new(command, params));
    let packed = live("asset.pack", json!({ "path": project.0, "out": out }))?;
    let listing = live("asset.list", json!({ "pack": out }))?;
    assert_eq!(packed["digest"], listing["digest"]);
    assert_eq!(listing, list(&project.0)?);
    session.shutdown()?;
    Ok(())
}

#[test]
fn live_and_offline_pack_report_a_missing_project_root() -> Test {
    let sandbox = Project::new("missing-root")?;
    let root = sandbox.0.join("missing");
    let request = Request::new(
        "asset.pack",
        json!({ "path": root, "out": root.join("game.pack") }),
    );
    let session = SessionHandle::start_empty()?;
    let live = refusal(session.dispatch(&request))?;
    session.shutdown()?;
    let offline = refusal(dispatch_offline(&request))?;
    assert_eq!(
        (live.code.as_str(), offline.code.as_str()),
        ("project.not_found", "project.not_found")
    );
    Ok(())
}

#[test]
fn live_pack_advertises_the_allowed_states() -> Test {
    let command = eng_control::command_specs()
        .iter()
        .find(|command| command.name == "asset.pack")
        .ok_or("missing asset.pack")?;
    assert_eq!(command.valid_states, ["offline", "paused", "failed"]);
    Ok(())
}

#[test]
fn live_pack_requires_a_pause_while_running() -> Test {
    let project = Project::new("live-pause")?;
    let out = project.0.join("art/game.pack");
    let request = Request::new("asset.pack", json!({ "path": project.0, "out": out }));
    let session = SessionHandle::start_empty()?;
    session.dispatch(&Request::new("resume", json!({})))?;
    let error = refusal(session.dispatch(&request))?;
    assert_eq!(error.code, "session.invalid_state");
    assert_eq!(error.class(), ErrorClass::SessionState);
    assert!(!out.try_exists()?);

    session.dispatch(&Request::new("pause", json!({})))?;
    let packed = session.dispatch(&request)?;
    assert_eq!(packed["path"], json!(out));
    assert_eq!(packed["digest"], hex_digest(&fs::read(&out)?));
    session.shutdown()?;
    Ok(())
}

fn refuse_live_pack(project: &Path, out: &Path) -> Test {
    let session = SessionHandle::start_empty()?;
    let request = Request::new("asset.pack", json!({ "path": project, "out": out }));
    let error = refusal(session.dispatch(&request))?;
    assert_eq!(error.code, "asset.invalid_args");
    assert_eq!(error.class(), ErrorClass::Usage);
    assert_eq!(error.file(), out.to_str());
    assert!(!out.try_exists()?);
    session.shutdown()?;
    Ok(())
}

#[test]
fn live_pack_does_not_turn_a_directory_path_into_a_file() -> Test {
    let project = Project::new("live-directory")?;
    let file = project.0.join("game.pack");
    for out in [file.join(""), file.join(".")] {
        refuse_live_pack(&project.0, &out)?;
        assert!(!file.try_exists()?);
    }
    Ok(())
}

#[test]
fn live_pack_refuses_an_absolute_path_outside_the_project() -> Test {
    let sandbox = Project::new("live-absolute")?;
    sandbox.write("game/game.toml", "[bricks]\n")?;
    let other = sandbox.0.join("game-backup");
    fs::create_dir(&other)?;
    refuse_live_pack(&sandbox.0.join("game"), &other.join("game.pack"))
}

#[test]
fn live_pack_refuses_escape_from_the_default_project() -> Test {
    if !Path::new("game.toml").is_file() {
        let project = Project::new("default-root")?;
        let test = std::thread::current();
        let name = test.name().ok_or("missing test name")?;
        let output = std::process::Command::new(std::env::current_exe()?)
            .current_dir(&project.0)
            .args(["--exact", name])
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8(output.stdout)?.contains(name));
        return Ok(());
    }
    let outside = Project::new("live-default")?;
    let out = outside.0.join("game.pack");
    let session = SessionHandle::start_empty()?;
    let request = Request::new("asset.pack", json!({ "out": out }));
    assert_eq!(
        refusal(session.dispatch(&request))?.code,
        "asset.invalid_args"
    );
    assert!(!out.try_exists()?);
    session.shutdown()?;
    Ok(())
}

#[test]
fn live_pack_refuses_a_parent_escape() -> Test {
    let sandbox = Project::new("live-parent")?;
    sandbox.write("game/game.toml", "[bricks]\n")?;
    let project = sandbox.0.join("game");
    refuse_live_pack(&project, &project.join("../game.pack"))?;
    refuse_live_pack(&project, &project.join("../missing/game.pack"))
}

#[cfg(unix)]
#[test]
fn live_pack_refuses_symlink_escapes() -> Test {
    let project = Project::new("live-link")?;
    let outside = Project::new("live-outside")?;
    let out = project.0.join("alias.pack");
    let target = outside.0.join("game.pack");
    std::os::unix::fs::symlink(&target, &out)?;
    refuse_live_pack(&project.0, &out)?;
    assert_eq!(fs::read_link(&out)?, target);
    std::os::unix::fs::symlink(&outside.0, project.0.join("link"))?;
    refuse_live_pack(&project.0, &project.0.join("link/game.pack"))
}

#[test]
fn the_schema_names_every_argument() {
    for (command, names, required) in [
        ("asset.list", ["pack", "path"], json!(null)),
        ("asset.pack", ["out", "path"], json!(["out"])),
    ] {
        let schema = command_input_schema(command);
        let properties = schema["properties"].as_object();
        let keys: Vec<&str> = properties
            .into_iter()
            .flat_map(|properties| properties.keys().map(String::as_str))
            .collect();
        assert_eq!(keys, names);
        assert_eq!(schema["required"], required);
        assert_eq!(schema["additionalProperties"], false);
    }
}
