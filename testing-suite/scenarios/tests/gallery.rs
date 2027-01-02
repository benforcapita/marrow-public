use std::fs;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};

use eng_control::capture::Picture;
use eng_control::jsonrpc::Connection;
use eng_control::recording::Recorded;
use eng_control::{SessionHandle, check_project_with_registry, mcp, png};
use eng_core::InspectValue;
use eng_gpu::{AdapterOverride, Session};
use serde_json::{Value, json};
use testing_suite::gallery::{self, Files};
use testing_suite::retro;

type Failure = Box<dyn std::error::Error>;
type Test<T = ()> = Result<T, Failure>;

const BLUE: [u8; 4] = [0x3B, 0x5D, 0xC9, 0xFF];
const RED: [u8; 4] = [0xB1, 0x3E, 0x53, 0xFF];
const SHIRT: (usize, usize) = (112, 127);
const SUITE: &str = env!("CARGO_BIN_EXE_testing-suite");

fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../projects/gallery")
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

struct Project {
    folder: PathBuf,
}

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let folder =
            std::env::temp_dir().join(format!("marrow-gallery-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let project = Self { folder };
        copy(&shipped(), &project.root())?;
        Ok(project)
    }

    fn root(&self) -> PathBuf {
        self.folder.join("game")
    }

    fn beside(&self, name: &str) -> String {
        self.folder.join(name).display().to_string()
    }

    fn open(&self) -> Test<Game> {
        let files = Files::Project(self.root());
        let (recorded, session) =
            gallery::open(files, AdapterOverride::Auto).map_err(|error| format!("{error:?}"))?;
        Ok(Game { recorded, session })
    }

    fn write_hero(&self, bytes: &[u8]) -> Test {
        Ok(fs::write(self.root().join("art/hero.png"), bytes)?)
    }

    fn paint_hero_red(&self) -> Test {
        self.write_hero(&png::encode(&Picture {
            width: 96,
            height: 24,
            rgba: RED.repeat(96 * 24),
        }))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Game {
    recorded: Recorded,
    session: Session,
}

impl Game {
    fn steps(&mut self, count: u32) -> Test {
        for _ in 0..count {
            self.recorded.step().map_err(|error| format!("{error:?}"))?;
        }
        Ok(())
    }

    fn reload(&mut self) -> Test<Value> {
        Ok(self
            .recorded
            .reload(false)
            .map_err(|error| format!("{error:?}"))?)
    }

    fn shirt(&mut self) -> Test<[u8; 4]> {
        self.recorded.draw().map_err(|error| format!("{error:?}"))?;
        let picture = self.session.picture()?;
        let at = (SHIRT.1 * picture.width as usize + SHIRT.0) * 4;
        let pixel = picture.rgba.get(at..at + 4).ok_or("outside the picture")?;
        Ok(pixel.try_into()?)
    }
}

#[test]
fn an_oversize_pack_is_refused_before_it_is_read() -> Test {
    let project = Project::new("oversize")?;
    let pack = project.beside("oversize.pack");
    let limit = eng_assets::Pack::MAX_BYTES;
    for length in [1 << 40, limit + 1] {
        fs::File::create(&pack)?.set_len(length)?;
        let error = gallery::open(Files::Pack(pack.clone().into()), AdapterOverride::Auto)
            .err()
            .ok_or("accepted an oversize pack")?;
        assert_eq!(
            (error.code.as_str(), error.message.as_str()),
            (
                "asset.invalid_pack",
                format!("The pack size of {length} bytes exceeds the limit of {limit} bytes.")
                    .as_str()
            )
        );
        assert_eq!(error.file(), Some(pack.as_str()));
    }
    Ok(())
}

#[test]
fn a_replaced_image_changes_the_picture() -> Test {
    let project = Project::new("replaced")?;
    let mut game = project.open()?;
    game.steps(1)?;
    assert_eq!(game.shirt()?, BLUE);
    project.paint_hero_red()?;
    let answer = game.reload()?;
    assert_eq!(
        (&answer["state"], &answer["from_tick"]),
        (&json!("staged"), &json!(2))
    );
    assert_eq!(game.shirt()?, BLUE);
    game.steps(1)?;
    assert_eq!(game.shirt()?, RED);
    Ok(())
}

#[test]
fn entities_are_the_same_with_and_without_a_reload() -> Test {
    let project = Project::new("entities")?;
    let (mut changed, mut untouched) = (project.open()?, project.open()?);
    changed.steps(3)?;
    untouched.steps(3)?;
    project.paint_hero_red()?;
    changed.reload()?;
    changed.steps(5)?;
    untouched.steps(5)?;
    assert_eq!((changed.shirt()?, untouched.shirt()?), (RED, BLUE));
    let entities = changed.recorded.runtime().inspect()?;
    assert_eq!(entities, untouched.recorded.runtime().inspect()?);
    let hero = entities.iter().find(|entity| entity.kind == "hero");
    assert_eq!(
        hero.and_then(|hero| hero.values.get("steps")),
        Some(&InspectValue::U64(7))
    );
    Ok(())
}

#[test]
fn a_broken_image_leaves_the_picture() -> Test {
    let project = Project::new("broken")?;
    let mut game = project.open()?;
    game.steps(1)?;
    project.write_hero(b"broken")?;
    let refused = game
        .recorded
        .reload(false)
        .err()
        .ok_or("took a bad image")?;
    assert_eq!(
        (refused.code.as_str(), refused.file()),
        ("asset.invalid_data", Some("art/hero.png"))
    );
    game.steps(1)?;
    assert_eq!(game.shirt()?, BLUE);
    project.paint_hero_red()?;
    game.reload()?;
    game.steps(1)?;
    assert_eq!(game.shirt()?, RED);
    Ok(())
}

#[test]
fn a_brick_that_was_not_built_in_needs_a_rebuild() -> Test {
    let project = Project::new("rebuild")?;
    let mut game = project.open()?;
    let manifest = project.root().join("game.toml");
    let bricks = fs::read_to_string(&manifest)?;
    fs::write(
        &manifest,
        format!("{bricks}\n[bricks.input]\nversion = \"0.1.0\"\n"),
    )?;
    let refused = game.recorded.reload(true).err().ok_or("took a new brick")?;
    assert_eq!(
        (refused.code.as_str(), refused.file()),
        ("reload.rebuild_needed", Some("game.toml"))
    );
    game.steps(1)?;
    assert_eq!(game.shirt()?, BLUE);
    Ok(())
}

fn eng(args: &[&str]) -> Test<Value> {
    let (mut answer, mut problem) = (Vec::new(), Vec::new());
    let exit = eng_cli::execute(args.iter().map(Into::into), &mut answer, &mut problem);
    assert_eq!(String::from_utf8_lossy(&problem), "", "{args:?}");
    assert_eq!(exit, ExitCode::SUCCESS, "{args:?}");
    Ok(serde_json::from_slice(&answer)?)
}

#[test]
fn a_pack_and_a_folder_give_the_same_picture() -> Test {
    let project = Project::new("pack")?;
    let (root, pack) = (
        project.root().display().to_string(),
        project.beside("gallery.pack"),
    );
    eng(&["asset", "pack", "--path", &root, "--out", &pack])?;
    let shoot = |flag: &str, files: &str, out: &str| -> Test<Vec<u8>> {
        let out = project.beside(out);
        let args = [
            "capture", "--game", "gallery", "--frames", "9", "--out", &out,
        ];
        let run = Command::new(SUITE)
            .args(args)
            .args([flag, files])
            .output()?;
        assert_eq!(String::from_utf8_lossy(&run.stderr), "", "{flag}");
        let shots: Value = serde_json::from_slice(&run.stdout)?;
        let path = shots["frames"][0]["path"].as_str().ok_or("no picture")?;
        Ok(fs::read(path)?)
    };
    let loose = shoot("--project", &root, "loose")?;
    assert_eq!(shoot("--pack", &pack, "packed")?, loose);
    project.paint_hero_red()?;
    assert_ne!(shoot("--project", &root, "edited")?, loose);
    assert_eq!(shoot("--pack", &pack, "packed-again")?, loose);
    Ok(())
}

#[test]
fn the_gallery_passes_check() -> Test {
    let root = shipped();
    let checked = eng(&["check", "--path", &root.display().to_string()])?;
    assert_eq!(
        (&checked["ok"], &checked["providers"]["renderer"]),
        (&json!(true), &json!("render-retro"))
    );
    assert_eq!(
        check_project_with_registry(&root, &gallery::registry()?)
            .map_err(|error| format!("{error:?}"))?,
        checked
    );
    Ok(())
}

#[test]
fn the_gallery_manifest_is_the_bricks_own() -> Test {
    let copy = fs::read_to_string(shipped().join("bricks/render-retro/brick.toml"))?;
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bricks/render-retro/brick.toml");
    assert_eq!(copy, fs::read_to_string(own)?);
    Ok(())
}

struct Server {
    process: Child,
    address: String,
}

impl Server {
    fn listen(root: &str) -> Test<Self> {
        let mut process = Command::new(SUITE)
            .args(["serve", "--game", "gallery", "--project", root])
            .args(["--listen", "127.0.0.1:0"])
            .stderr(Stdio::piped())
            .spawn()?;
        let problems = process.stderr.take();
        let mut server = Self {
            process,
            address: String::new(),
        };
        let mut line = String::new();
        BufReader::new(problems.ok_or("no standard error")?).read_line(&mut line)?;
        let said: Value = serde_json::from_str(&line)?;
        server.address = said["listening"].as_str().ok_or(line)?.into();
        Ok(server)
    }

    fn rpc(&self, method: &str) -> Test<Value> {
        let stream = Connection::open(&self.address)?;
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": {} });
        writeln!(&*stream, "{call}")?;
        let mut line = String::new();
        BufReader::new(&*stream).read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn mcp_call(command: &str) -> String {
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": mcp::mcp_tool_name(command), "arguments": {},
    }});
    format!("{call}\n")
}

#[test]
fn reload_answers_alike_three_ways() -> Test {
    let project = Project::new("ways")?;
    let mut server = Server::listen(&project.root().display().to_string())?;
    let Game { recorded, session } = project.open()?;
    let live = SessionHandle::start_with_pictures(recorded, retro::camera(session));
    project.paint_hero_red()?;

    let cli = eng(&["reload", "--connect", &server.address])?;
    assert_eq!(
        (&cli["state"], &cli["from_tick"], &cli["changed"]),
        (
            &json!("staged"),
            &json!(1),
            &json!([{
                "kind": "image",
                "id": "hero",
                "files": ["art/hero.png"],
                "affects": ["scenes/gallery.scene.json"],
            }])
        )
    );
    assert_eq!(server.rpc("reload")?["result"], cli);

    let mut answer = Vec::new();
    mcp::serve_stdio(Some(&live), Cursor::new(mcp_call("reload")), &mut answer)
        .map_err(|error| error.code)?;
    let answer: Value = serde_json::from_slice(&answer)?;
    assert_eq!(answer["result"]["isError"], false);
    assert_eq!(answer["result"]["structuredContent"], cli);

    eng(&["shutdown", "--connect", &server.address])?;
    assert!(server.process.wait()?.success());
    Ok(())
}

#[test]
fn serve_mcp_answers_on_standard_output_until_its_input_ends() -> Test {
    let mut process = Command::new(SUITE)
        .args(["serve", "--mcp", "--game", "gallery", "--project"])
        .arg(shipped())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = process.stdin.take().ok_or("no standard input")?;
    input.write_all(mcp_call("status").as_bytes())?;
    drop(input);
    let output = process.wait_with_output()?;
    assert!(output.status.success());
    let answer: Value = serde_json::from_slice(&output.stdout)?;
    let status = &answer["result"]["structuredContent"];
    assert_eq!(status["state"], "paused");
    assert_eq!(status["assets"]["staged"], Value::Null);
    assert!(status["assets"]["published"].is_string(), "{answer}");
    Ok(())
}

#[test]
fn a_wrong_call_for_the_gallery_fails_with_a_code() -> Test {
    let capture = ["capture", "--frames", "2", "--out", "never", "--game"];
    let serve = ["serve", "--game"];
    for (command, args, code) in [
        (&capture[..], &["gallery"][..], "capture.invalid_args"),
        (
            &capture,
            &["gallery", "--project", "a", "--pack", "b"],
            "capture.invalid_args",
        ),
        (
            &capture,
            &["flat", "--project", "a"],
            "capture.invalid_args",
        ),
        (&serve, &["gallery", "--mcp"], "serve.invalid_args"),
        (
            &serve,
            &["flat", "--project", "a", "--mcp"],
            "serve.invalid_args",
        ),
        (&serve, &["gallery", "--project", "a"], "serve.invalid_args"),
        (
            &serve,
            &["gallery", "--project", "a", "--mcp", "--mcp"],
            "serve.invalid_args",
        ),
        (
            &serve,
            &["gallery", "--project", "a", "--mcp", "--listen", "b"],
            "serve.invalid_args",
        ),
    ] {
        let output = Command::new(SUITE).args(command).args(args).output()?;
        assert!(output.stdout.is_empty(), "{command:?} {args:?}");
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(error["code"], code, "{command:?} {args:?}");
        assert_eq!(output.status.code(), Some(2), "{command:?} {args:?}");
    }
    Ok(())
}
