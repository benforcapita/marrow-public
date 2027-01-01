use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use eng_assets::{Folder, Pack, ProjectPath, Snapshot, load, sha256};
use eng_control::{Request, SessionHandle, dispatch_offline, jsonrpc, mcp};
use serde_json::{Value, json};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-pr3-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("art"))?;
        fs::create_dir_all(root.join("scenes"))?;
        fs::create_dir_all(root.join("prefabs"))?;
        let project = Self(root);
        project.write("game.toml", "[bricks]\n")?;
        project.write(
            "assets.json",
            r#"{"schema_version":1,"images":{"hero":"art/hero.png"},"sprites":{"hero/run":{"image":"hero","x":0,"y":0,"width":1,"height":1,"frames":1,"pivot_x":0,"pivot_y":1,"units_per_pixel":1}}}"#,
        )?;
        project.write(
            "art/hero.png",
            eng_control::png::encode(&eng_control::capture::Picture {
                width: 2,
                height: 2,
                rgba: vec![255; 16],
            }),
        )?;
        project.write(
            "scenes/arena.scene.json",
            r#"{"schema_version":1,"prefabs":[{"id":"one","prefab":"prefabs/squad.prefab.json"}]}"#,
        )?;
        project.write(
            "prefabs/squad.prefab.json",
            r#"{"schema_version":1,"entities":[{"id":"lead","kind":"actor"}]}"#,
        )?;
        Ok(project)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> Test {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
        Ok(())
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn revision(root: &Path) -> Test<eng_assets::Revision> {
    let folder = Folder::new(root)?;
    let mut snapshot = Snapshot::new(&folder)?;
    snapshot.read(&ProjectPath::parse("game.toml")?)?;
    let items = load(&mut snapshot)?;
    Ok(snapshot.seal(items)?)
}

fn ask(command: &str, params: Value) -> Result<Value, eng_control::EngineError> {
    dispatch_offline(&Request::new(command, params))
}

fn with_index(index: &str, payload: &[u8]) -> Vec<u8> {
    let mut bytes = b"MARROWPK".to_vec();
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend((index.len() as u64).to_le_bytes());
    bytes.extend(index.as_bytes());
    bytes.extend(payload);
    bytes
}

#[test]
fn pr3_two_folders_give_the_same_pack_bytes() -> Test {
    use std::time::{Duration, UNIX_EPOCH};

    let first = Project::new("one")?;
    let second = Project::new("two")?;
    fs::File::open(first.0.join("art/hero.png"))?
        .set_modified(UNIX_EPOCH + Duration::from_secs(10))?;
    fs::File::open(second.0.join("art/hero.png"))?
        .set_modified(UNIX_EPOCH + Duration::from_secs(20))?;
    let a = revision(&first.0)?;
    let b = revision(&second.0)?;
    assert_eq!(a.pack(), b.pack());
    assert_eq!(a.digest(), b.digest());
    let bytes = a.pack();
    assert_eq!(&bytes[..8], b"MARROWPK");
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into()?), 1);
    let index_len = u64::from_le_bytes(bytes[12..20].try_into()?) as usize;
    let index = std::str::from_utf8(&bytes[20..20 + index_len])?;
    assert!(!index.contains(' '));
    let parsed: Value = serde_json::from_str(index)?;
    let files = parsed["files"].as_array().ok_or("files")?;
    let paths: Vec<&str> = files
        .iter()
        .filter_map(|file| file["path"].as_str())
        .collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted);
    Ok(())
}

#[test]
fn pr3_pack_gives_what_the_folder_gave() -> Test {
    let project = Project::new("round")?;
    let loose = revision(&project.0)?;
    let packed = {
        let pack = Pack::open(loose.pack())?;
        let mut snapshot = Snapshot::new(&pack)?;
        snapshot.read(&ProjectPath::parse("game.toml")?)?;
        let items = load(&mut snapshot)?;
        snapshot.seal(items)?
    };
    assert_eq!(packed.digest(), loose.digest());
    assert_eq!(packed.items(), loose.items());
    Ok(())
}

fn refused_pack(bytes: Vec<u8>, part: &str) -> Test {
    let error = Pack::open(bytes).err().ok_or("accepted an invalid pack")?;
    assert_eq!(error.code, "asset.invalid_pack", "{}", error.message);
    assert!(
        error.message.contains(part),
        "expected {part:?} in {:?}",
        error.message
    );
    Ok(())
}

#[test]
fn pr3_hostile_packs_are_refused() -> Test {
    let project = Project::new("hostile")?;
    let good = revision(&project.0)?.pack();

    let mut version = good.clone();
    version[8] = 2;
    refused_pack(version, "MARROWPK")?;

    let mut magic = good.clone();
    magic[0] = b'X';
    refused_pack(magic, "MARROWPK")?;

    let mut truncated = good.clone();
    truncated.pop();
    refused_pack(truncated, "past")?;

    let mut claimed = with_index(&"x".repeat(32), b"");
    claimed[12..20].copy_from_slice(&1_000_000u64.to_le_bytes());
    refused_pack(claimed, "longer than the pack")?;

    refused_pack(
        with_index(&"!".repeat((16 << 20) + 1), b""),
        "exceeds 16 MiB",
    )?;

    let overflow = with_index(
        &format!(
            r#"{{"files":[{{"path":"a.bin","offset":0,"length":1,"sha256":"{}"}},{{"path":"b.bin","offset":1,"length":{},"sha256":"{}"}}]}}"#,
            sha256::hex_digest(b"x"),
            u64::MAX,
            sha256::hex_digest(b"y")
        ),
        b"xy",
    );
    refused_pack(overflow, "past")?;

    let unsorted = with_index(
        &format!(
            r#"{{"files":[{{"path":"b.bin","offset":0,"length":1,"sha256":"{}"}},{{"path":"a.bin","offset":1,"length":1,"sha256":"{}"}}]}}"#,
            sha256::hex_digest(b"x"),
            sha256::hex_digest(b"y")
        ),
        b"xy",
    );
    refused_pack(unsorted, "sorted and unique")?;

    let case_collision = with_index(
        &format!(
            r#"{{"files":[{{"path":"A.bin","offset":0,"length":1,"sha256":"{}"}},{{"path":"a.bin","offset":1,"length":1,"sha256":"{}"}}]}}"#,
            sha256::hex_digest(b"x"),
            sha256::hex_digest(b"y")
        ),
        b"xy",
    );
    refused_pack(case_collision, "sorted and unique")?;

    let gap = with_index(
        &format!(
            r#"{{"files":[{{"path":"a.bin","offset":0,"length":1,"sha256":"{}"}},{{"path":"b.bin","offset":2,"length":1,"sha256":"{}"}}]}}"#,
            sha256::hex_digest(b"x"),
            sha256::hex_digest(b"y")
        ),
        b"xzy",
    );
    refused_pack(gap, "not contiguous")?;

    let wrong_hash = with_index(
        r#"{"files":[{"path":"a.bin","offset":0,"length":1,"sha256":"00"}]}"#,
        b"x",
    );
    refused_pack(wrong_hash, "SHA-256")?;

    let mut trailing = with_index(
        &format!(
            r#"{{"files":[{{"path":"a.bin","offset":0,"length":1,"sha256":"{}"}}]}}"#,
            sha256::hex_digest(b"x")
        ),
        b"x",
    );
    trailing.push(b'z');
    refused_pack(trailing, "bytes after the last file")?;
    Ok(())
}

#[test]
fn pr3_concurrent_listings_agree() -> Test {
    let project = Project::new("concurrent")?;
    let path = project.0.display().to_string();
    let first = std::thread::spawn({
        let path = path.clone();
        move || ask("asset.list", json!({ "path": path }))
    });
    let second = ask("asset.list", json!({ "path": path }))?;
    let first = first
        .join()
        .map_err(|_panic| "listing thread panicked")?
        .map_err(|error| error.code)?;
    assert_eq!(first, second);
    Ok(())
}

#[test]
fn pr3_unread_packed_file_is_refused() -> Test {
    let project = Project::new("unread")?;
    project.write("notes.txt", "nothing reads this")?;
    let folder = Folder::new(&project.0)?;
    let mut snapshot = Snapshot::new(&folder)?;
    snapshot.read(&ProjectPath::parse("game.toml")?)?;
    snapshot.read(&ProjectPath::parse("notes.txt")?)?;
    let items = load(&mut snapshot)?;
    let pack = Pack::open(snapshot.seal(items)?.pack())?;
    let mut packed = Snapshot::new(&pack)?;
    packed.read(&ProjectPath::parse("game.toml")?)?;
    let items = load(&mut packed)?;
    let error = packed
        .seal(items)
        .err()
        .ok_or("accepted a pack file that nothing read")?;
    assert_eq!(error.code, "asset.invalid_pack");
    Ok(())
}

#[test]
fn pr3_check_list_and_pack_agree() -> Test {
    let project = Project::new("cmds")?;
    let path = project.0.display().to_string();
    let checked = ask("check", json!({ "path": path }))?;
    assert_eq!(checked["ok"], true);
    let listing = ask("asset.list", json!({ "path": path }))?;
    let hero = listing["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["kind"] == "image" && item["id"] == "hero")
        .ok_or("missing hero")?;
    assert_eq!(hero["used_by"], json!(["sprite:hero/run"]));
    let out = project.0.join("game.pack");
    let packed = ask(
        "asset.pack",
        json!({ "path": path, "out": out.display().to_string() }),
    )?;
    let packed_list = ask("asset.list", json!({ "pack": out.display().to_string() }))?;
    assert_eq!(listing["digest"], packed["digest"]);
    assert_eq!(packed_list, listing);
    Ok(())
}

#[test]
fn pr3_check_reports_a_broken_image() -> Test {
    let project = Project::new("broken")?;
    project.write("art/hero.png", "not a picture")?;
    let error = ask("check", json!({ "path": project.0.display().to_string() }))
        .err()
        .ok_or("check accepted a broken image")?;
    assert_eq!(error.code, "asset.invalid_data");
    assert_eq!(error.file(), Some("art/hero.png"));
    assert!(!error.hint.is_empty());
    Ok(())
}

#[test]
fn pr3_failed_pack_keeps_the_old_file() -> Test {
    let project = Project::new("keep")?;
    let out = project.0.join("game.pack");
    ask(
        "asset.pack",
        json!({ "path": project.0.display().to_string(), "out": out.display().to_string() }),
    )?;
    let old = fs::read(&out)?;
    project.write("art/hero.png", "not a picture")?;
    let error = ask(
        "asset.pack",
        json!({ "path": project.0.display().to_string(), "out": out.display().to_string() }),
    )
    .err()
    .ok_or("packed a broken project")?;
    assert_eq!(error.code, "asset.invalid_data");
    assert_eq!(fs::read(&out)?, old);
    Ok(())
}

#[test]
fn pr3_listing_a_folder_and_a_pack_at_once_is_refused() -> Test {
    let error = ask("asset.list", json!({ "path": ".", "pack": "game.pack" }))
        .err()
        .ok_or("listed a folder and a pack together")?;
    assert_eq!(error.code, "asset.invalid_args");
    assert_eq!(error.jsonrpc_code(), -32602);
    Ok(())
}

#[test]
fn pr3_backslash_scene_path_finds_the_packed_prefab() -> Test {
    let project = Project::new("slash")?;
    project.write(
        "game.toml",
        "start_scene = '.\\scenes\\\\arena.scene.json'\n[bricks]\n",
    )?;
    project.write(
        "scenes/arena.scene.json",
        r#"{"schema_version":1,"prefabs":[{"id":"one","prefab":".\\prefabs\\squad.prefab.json"}]}"#,
    )?;
    let out = project.0.join("game.pack");
    ask(
        "asset.pack",
        json!({ "path": project.0.display().to_string(), "out": out.display().to_string() }),
    )?;
    let packed = ask("asset.list", json!({ "pack": out.display().to_string() }))?;
    let loose = ask(
        "asset.list",
        json!({ "path": project.0.display().to_string() }),
    )?;
    assert_eq!(packed, loose);
    Ok(())
}

#[test]
fn pr3_prefab_outside_prefabs_is_packed() -> Test {
    let project = Project::new("far")?;
    project.write(
        "prefabs/squad.prefab.json",
        r#"{"schema_version":1,"prefabs":[{"id":"far","prefab":"units/far.prefab.json"}]}"#,
    )?;
    project.write("units/far.prefab.json", r#"{"schema_version":1}"#)?;
    let listing = ask(
        "asset.list",
        json!({ "path": project.0.display().to_string() }),
    )?;
    let paths: Vec<&str> = listing["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|file| file["path"].as_str())
        .collect();
    assert!(paths.contains(&"units/far.prefab.json"));
    Ok(())
}

#[test]
fn pr3_three_ways_answer_alike() -> Test {
    let project = Project::new("ways")?;
    let path = project.0.display().to_string();
    let params = json!({ "path": path });
    let offline = ask("asset.list", params.clone())?;
    same_three_ways(
        "asset.list",
        "eng_asset_list",
        params.clone(),
        &offline,
        &["asset", "list", "--path", &path],
    )?;

    let checked = ask("check", params.clone())?;
    same_three_ways(
        "check",
        "eng_check",
        params.clone(),
        &checked,
        &["check", "--path", &path],
    )?;

    let out = project.0.join("game.pack");
    let out_text = out.display().to_string();
    let pack_params = json!({ "path": path, "out": out_text });
    let packed = ask("asset.pack", pack_params.clone())?;
    same_three_ways(
        "asset.pack",
        "eng_asset_pack",
        pack_params,
        &packed,
        &["asset", "pack", "--path", &path, "--out", &out_text],
    )?;
    Ok(())
}

fn same_three_ways(
    method: &str,
    tool: &str,
    params: Value,
    expected: &Value,
    cli: &[&str],
) -> Test {
    let session = SessionHandle::start_empty()?;
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let mut output = Vec::new();
    jsonrpc::serve_reader_writer(
        Some(&session),
        Cursor::new(format!("{request}\n")),
        &mut output,
        false,
    )?;
    let rpc: Value = serde_json::from_slice(&output)?;
    assert_eq!(rpc["result"], *expected);
    session.shutdown()?;

    let session = SessionHandle::start_empty()?;
    let call = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": tool, "arguments": params }
    });
    let mut mcp_out = Vec::new();
    mcp::serve_stdio(
        Some(&session),
        Cursor::new(format!("{call}\n")),
        &mut mcp_out,
    )?;
    let mcp_answer: Value = serde_json::from_slice(&mcp_out)?;
    assert_eq!(mcp_answer["result"]["isError"], false);
    assert_eq!(mcp_answer["result"]["structuredContent"], *expected);

    let mut cli_out = Vec::new();
    let mut cli_err = Vec::new();
    let exit = eng_cli::execute(
        cli.iter().copied().map(Into::into),
        &mut cli_out,
        &mut cli_err,
    );
    assert_eq!(exit, ExitCode::SUCCESS);
    assert_eq!(serde_json::from_slice::<Value>(&cli_out)?, *expected);
    Ok(())
}

#[test]
fn pr3_empty_folders_and_zero_length_manifest_are_handled() -> Test {
    let project = Project::new("empty")?;
    fs::remove_file(project.0.join("assets.json"))?;
    fs::remove_file(project.0.join("scenes/arena.scene.json"))?;
    fs::remove_file(project.0.join("prefabs/squad.prefab.json"))?;
    let listing = ask(
        "asset.list",
        json!({ "path": project.0.display().to_string() }),
    )?;
    assert_eq!(listing["items"], json!([]));
    project.write("assets.json", "")?;
    let error = ask(
        "asset.list",
        json!({ "path": project.0.display().to_string() }),
    )
    .err()
    .ok_or("accepted an empty assets.json")?;
    assert_eq!(error.code, "asset.invalid_manifest");
    Ok(())
}

fn nest_prefabs(project: &Project, from: usize) -> Test {
    for index in from..129 {
        let child = index + 1;
        project.write(
            &format!("prefabs/{index}.prefab.json"),
            format!(
                r#"{{"schema_version":1,"prefabs":[{{"id":"next","prefab":"prefabs/{child}.prefab.json"}}]}}"#
            ),
        )?;
    }
    project.write(
        "prefabs/129.prefab.json",
        r#"{"schema_version":1,"entities":[{"id":"leaf","kind":"actor"}]}"#,
    )?;
    Ok(())
}

#[test]
fn pr3_prefab_depth_128_is_accepted() -> Test {
    let project = Project::new("depth-ok")?;
    nest_prefabs(&project, 2)?;
    project.write(
        "scenes/arena.scene.json",
        r#"{"schema_version":1,"prefabs":[{"id":"root","prefab":"prefabs/2.prefab.json"}]}"#,
    )?;
    let listing = ask(
        "asset.list",
        json!({ "path": project.0.display().to_string() }),
    )?;
    assert!(listing["digest"].as_str().is_some());
    Ok(())
}

#[test]
fn pr3_prefab_depth_limit_is_enforced() -> Test {
    let project = Project::new("depth")?;
    nest_prefabs(&project, 0)?;
    project.write(
        "scenes/arena.scene.json",
        r#"{"schema_version":1,"prefabs":[{"id":"root","prefab":"prefabs/0.prefab.json"}]}"#,
    )?;
    let error = ask(
        "asset.list",
        json!({ "path": project.0.display().to_string() }),
    )
    .err()
    .ok_or("accepted prefab nesting past the limit")?;
    assert_eq!(error.code, "scene.invalid_format");
    assert!(
        error.message.contains("Prefab nesting exceeds 128"),
        "{}",
        error.message
    );
    Ok(())
}
