use std::fs;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};

use eng_control::capture::Picture;
use eng_control::jsonrpc::Connection;
use eng_control::recording::Recorded;
use eng_control::{SessionHandle, mcp, png};
use eng_gpu::{AdapterOverride, Session};
use serde_json::{Value, json};
use testing_suite::gallery::{self, Files};
use testing_suite::retro;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

const BLUE: [u8; 4] = [0x3B, 0x5D, 0xC9, 0xFF];
const RED: [u8; 4] = [0xB1, 0x3E, 0x53, 0xFF];
const SHIRT: (usize, usize) = (112, 127);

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

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let folder = std::env::temp_dir().join(format!(
            "marrow-review-gallery-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        copy(&shipped(), &folder)?;
        Ok(Self(folder))
    }

    fn paint_red(&self) -> Test {
        fs::write(
            self.0.join("art/hero.png"),
            png::encode(&Picture {
                width: 96,
                height: 24,
                rgba: RED.repeat(96 * 24),
            }),
        )?;
        Ok(())
    }

    fn open(&self) -> Test<Game> {
        let (recorded, session) =
            gallery::open(Files::Project(self.0.clone()), AdapterOverride::Auto)
                .map_err(|error| format!("{error:?}"))?;
        Ok(Game { recorded, session })
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Game {
    recorded: Recorded,
    session: Session,
}

impl Game {
    fn shirt(&mut self) -> Test<[u8; 4]> {
        self.recorded.draw().map_err(|error| format!("{error:?}"))?;
        let picture = self.session.picture()?;
        let at = (SHIRT.1 * picture.width as usize + SHIRT.0) * 4;
        Ok(picture.rgba.get(at..at + 4).ok_or("outside")?.try_into()?)
    }
}

#[test]
fn pr4_replaced_image_changes_the_picture_from_the_next_tick() -> Test {
    let project = Project::new("replaced")?;
    let mut game = project.open()?;
    game.recorded.step().map_err(|error| format!("{error:?}"))?;
    assert_eq!(game.shirt()?, BLUE);
    project.paint_red()?;
    let answer = game
        .recorded
        .reload(false)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(answer["from_tick"], 2);
    assert_eq!(game.shirt()?, BLUE);
    game.recorded.step().map_err(|error| format!("{error:?}"))?;
    assert_eq!(game.shirt()?, RED);
    Ok(())
}

#[test]
fn pr4_entities_are_the_same_with_and_without_a_reload() -> Test {
    let project = Project::new("entities")?;
    let mut changed = project.open()?;
    let mut untouched = project.open()?;
    for _ in 0..3 {
        changed
            .recorded
            .step()
            .map_err(|error| format!("{error:?}"))?;
        untouched
            .recorded
            .step()
            .map_err(|error| format!("{error:?}"))?;
    }
    project.paint_red()?;
    changed
        .recorded
        .reload(false)
        .map_err(|error| format!("{error:?}"))?;
    for _ in 0..5 {
        changed
            .recorded
            .step()
            .map_err(|error| format!("{error:?}"))?;
        untouched
            .recorded
            .step()
            .map_err(|error| format!("{error:?}"))?;
    }
    assert_eq!((changed.shirt()?, untouched.shirt()?), (RED, BLUE));
    assert_eq!(
        changed.recorded.runtime().inspect()?,
        untouched.recorded.runtime().inspect()?
    );
    Ok(())
}

#[test]
fn pr4_broken_image_leaves_the_picture() -> Test {
    let project = Project::new("broken")?;
    let mut game = project.open()?;
    game.recorded.step().map_err(|error| format!("{error:?}"))?;
    fs::write(project.0.join("art/hero.png"), "broken")?;
    let error = game
        .recorded
        .reload(false)
        .err()
        .ok_or("took a broken image")?;
    assert_eq!(error.code, "asset.invalid_data");
    game.recorded.step().map_err(|error| format!("{error:?}"))?;
    assert_eq!(game.shirt()?, BLUE);
    Ok(())
}

#[test]
fn pr4_pack_and_folder_give_the_same_picture() -> Test {
    let project = Project::new("pack")?;
    let pack = project.0.join("gallery.pack");
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let exit = eng_cli::execute(
        [
            "asset",
            "pack",
            "--path",
            &project.0.display().to_string(),
            "--out",
            &pack.display().to_string(),
        ]
        .into_iter()
        .map(Into::into),
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(exit, ExitCode::SUCCESS);
    let (mut loose, loose_session) =
        gallery::open(Files::Project(project.0.clone()), AdapterOverride::Auto)
            .map_err(|error| format!("{error:?}"))?;
    let (mut packed, packed_session) = gallery::open(Files::Pack(pack), AdapterOverride::Auto)
        .map_err(|error| format!("{error:?}"))?;
    for _ in 0..9 {
        loose.step().map_err(|error| format!("{error:?}"))?;
        packed.step().map_err(|error| format!("{error:?}"))?;
    }
    loose.draw().map_err(|error| format!("{error:?}"))?;
    packed.draw().map_err(|error| format!("{error:?}"))?;
    assert_eq!(loose_session.picture()?, packed_session.picture()?);
    Ok(())
}

#[test]
fn pr4_gallery_passes_check() -> Test {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let path = shipped().display().to_string();
    let exit = eng_cli::execute(
        ["check", "--path", &path].into_iter().map(Into::into),
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(exit, ExitCode::SUCCESS);
    let checked: Value = serde_json::from_slice(&stdout)?;
    assert_eq!(checked["ok"], true);
    Ok(())
}

const SUITE: &str = env!("CARGO_BIN_EXE_testing-suite");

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

fn suite(args: &[&str]) -> Test<Value> {
    let (mut answer, mut problem) = (Vec::new(), Vec::new());
    let exit = eng_cli::execute(args.iter().map(Into::into), &mut answer, &mut problem);
    assert_eq!(String::from_utf8_lossy(&problem), "", "{args:?}");
    assert_eq!(exit, ExitCode::SUCCESS, "{args:?}");
    Ok(serde_json::from_slice(&answer)?)
}

#[test]
fn pr4_gallery_manifest_is_the_bricks_own() -> Test {
    let copy = fs::read_to_string(shipped().join("bricks/render-retro/brick.toml"))?;
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bricks/render-retro/brick.toml");
    assert_eq!(copy, fs::read_to_string(own)?);
    Ok(())
}

#[test]
fn pr4_reload_answers_alike_three_ways() -> Test {
    let project = Project::new("ways")?;
    let mut server = Server::listen(&project.0.display().to_string())?;
    let (recorded, session) =
        gallery::open(Files::Project(project.0.clone()), AdapterOverride::Auto)
            .map_err(|error| format!("{error:?}"))?;
    let live = SessionHandle::start_with_pictures(recorded, retro::camera(session));
    project.paint_red()?;

    let cli = suite(&["reload", "--connect", &server.address])?;
    assert_eq!(cli["state"], "staged");
    assert_eq!(server.rpc("reload")?["result"], cli);

    let mut answer = Vec::new();
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": mcp::mcp_tool_name("reload"), "arguments": {},
    }});
    mcp::serve_stdio(Some(&live), Cursor::new(format!("{call}\n")), &mut answer)
        .map_err(|error| error.code)?;
    let answer: Value = serde_json::from_slice(&answer)?;
    assert_eq!(answer["result"]["isError"], false);
    assert_eq!(answer["result"]["structuredContent"], cli);

    suite(&["shutdown", "--connect", &server.address])?;
    assert!(server.process.wait()?.success());
    Ok(())
}

#[test]
fn pr4_serve_mcp_answers_until_its_input_ends() -> Test {
    let mut process = Command::new(SUITE)
        .args(["serve", "--mcp", "--game", "gallery", "--project"])
        .arg(shipped())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = process.stdin.take().ok_or("no standard input")?;
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": mcp::mcp_tool_name("status"), "arguments": {},
    }});
    input.write_all(format!("{call}\n").as_bytes())?;
    drop(input);
    let output = process.wait_with_output()?;
    assert!(output.status.success());
    let answer: Value = serde_json::from_slice(&output.stdout)?;
    let status = &answer["result"]["structuredContent"];
    assert_eq!(status["state"], "paused");
    assert_eq!(status["assets"]["staged"], Value::Null);
    assert!(status["assets"]["published"].is_string());
    Ok(())
}
