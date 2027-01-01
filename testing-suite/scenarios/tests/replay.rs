//! `walk`, recorded and replayed without a window: the proof of step 08.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use eng_control::recording::Recorded;
use eng_control::replay::{self, Order};
use eng_control::{Request, SessionHandle, mcp};
use eng_core::EntitySnapshot;
use eng_gpu::{AdapterOverride, Picture, Session};
use eng_platform::input::{
    DeviceInput, InputCapture, PointerButton, RawInput, RawKey, RawKeyCode, RawPointer,
};
use serde_json::{Value, json};
use testing_suite::{commands, retro};

type Failure = Box<dyn std::error::Error>;

fn key(code: RawKeyCode, pressed: bool) -> RawInput {
    RawInput::Key(RawKey { code, pressed })
}

fn moved((x, y): (f32, f32)) -> RawInput {
    RawInput::Pointer(RawPointer::Moved { x, y })
}

fn button(pressed: bool) -> RawInput {
    RawInput::Pointer(RawPointer::Button {
        button: PointerButton::Left,
        pressed,
    })
}

/// A file or folder named for the test. Tests run at once, so every caller
/// passes its own `name`, unique inside the test binary.
fn place(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("marrow-suite-replay-{name}-{}", std::process::id()))
}

/// The game with a keyboard and a mouse, in a window of 960x540.
struct Played {
    game: Recorded,
    session: Session,
    devices: InputCapture,
}

impl Played {
    fn faulty(fail_on_tick: u64) -> Result<Self, Failure> {
        let (game, session) = retro::open_faulty("walk", AdapterOverride::Auto, fail_on_tick)?;
        let mut devices = InputCapture::new();
        devices.resized(960, 540);
        Ok(Self {
            game,
            session,
            devices,
        })
    }

    /// Plays one tick after these things happened.
    fn tick(&mut self, happened: &[RawInput]) -> Result<(), Failure> {
        happened.iter().for_each(|input| self.devices.push(*input));
        retro::press(&mut self.game, &self.devices.tick())?;
        self.game.step()?;
        Ok(())
    }

    fn picture(&mut self) -> Result<Picture, Failure> {
        self.game.draw()?;
        Ok(self.session.picture()?)
    }
}

/// Walking, a jump, a changed binding and a click, over 120 ticks.
fn script() -> Vec<Vec<RawInput>> {
    let mut ticks: Vec<Vec<RawInput>> = vec![vec![]; 120];
    ticks[0] = vec![key(RawKeyCode::KeyD, true)];
    ticks[29] = vec![key(RawKeyCode::KeyD, false)];
    ticks[39] = vec![key(RawKeyCode::Space, true)];
    ticks[40] = vec![key(RawKeyCode::Space, false)];
    ticks[49] = vec![key(RawKeyCode::KeyR, true)];
    ticks[50] = vec![key(RawKeyCode::KeyR, false)];
    ticks[59] = vec![key(RawKeyCode::KeyF, true)];
    ticks[79] = vec![moved((100.0, 40.0)), button(true)];
    ticks[80] = vec![button(false)];
    ticks[81] = vec![key(RawKeyCode::KeyF, false)];
    ticks
}

#[test]
fn a_played_game_replays_without_a_window() -> Result<(), Failure> {
    let (game, session) = retro::open("walk", AdapterOverride::Auto)?;
    let mut devices = InputCapture::new();
    devices.resized(960, 540);
    let mut played = Played {
        game,
        session,
        devices,
    };
    let mut noted: Vec<Vec<EntitySnapshot>> = Vec::new();
    let mut originals: BTreeMap<u64, Picture> = BTreeMap::new();
    for (at, happened) in script().iter().enumerate() {
        played.tick(happened)?;
        noted.push(played.game.runtime().inspect()?);
        let tick = at as u64 + 1;
        if matches!(tick, 1 | 59 | 119) {
            originals.insert(tick, played.picture()?);
        }
    }
    let path = place("full");
    let written = played.game.record(&path)?;
    assert_eq!(written["ticks"], json!(120));

    // The recording holds the playthrough: the held key is one span, the
    // click and the binding change are there, and it ends at tick 120.
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains("\"recording\":1"));
    assert!(text.contains("KeyD"), "the walking key is recorded");
    assert!(text.contains("KeyR"), "the binding change is recorded");
    assert!(text.contains("\"end\":120"));

    // A full replay ends the same and writes the pictures of 1, 59 and 119.
    let out = place("frames");
    let _ = std::fs::remove_dir_all(&out);
    let result = retro::replay_game(
        "walk",
        AdapterOverride::Auto,
        &path.display().to_string(),
        None,
        &[1, 59, 119],
        Some(&out.display().to_string()),
    )?;
    assert_eq!(result["tick"], json!(120));
    assert_eq!(result["same_end"], json!(true));
    assert_eq!(result["frames"].as_array().ok_or("no frames")?.len(), 3);
    for frame in [1u64, 59, 119] {
        let written = std::fs::read(out.join(format!("frame-{frame:06}.png")))?;
        assert!(
            written.starts_with(b"\x89PNG"),
            "frame {frame} is not a PNG"
        );
    }

    // The entities match on every tick: replay to tick 1, then `step`
    // continues the replay, feeding the recorded calls in their own ticks.
    let (mut stepped, _session) = retro::open("walk", AdapterOverride::Auto)?;
    let order = Order::parse(&json!({ "file": path.display().to_string(), "until": 1 }))?;
    replay::replay(&mut stepped, None, &order, || false)?;
    assert_eq!(stepped.runtime().inspect()?, noted[0], "tick 1");
    for tick in 2..=120u64 {
        stepped.step()?;
        assert_eq!(
            stepped.runtime().inspect()?,
            noted[(tick - 1) as usize],
            "tick {tick}"
        );
    }

    // The pictures match the original's at 1, 59 and 119.
    for frame in [1u64, 59, 119] {
        let (mut again, session) = retro::open("walk", AdapterOverride::Auto)?;
        let order = Order::parse(&json!({ "file": path.display().to_string(), "until": frame }))?;
        replay::replay(&mut again, None, &order, || false)?;
        again.draw()?;
        assert_eq!(
            session.picture()?,
            originals[&frame],
            "picture of tick {frame}"
        );
    }
    Ok(())
}

#[test]
fn a_fixed_fault_ends_differently() -> Result<(), Failure> {
    // `walk` with the proof's failing brick, walked and recorded as it fails.
    let path = place("fault");
    let mut played = Played::faulty(60)?;
    for at in 0..59 {
        let happened: &[RawInput] = if at == 0 {
            &[key(RawKeyCode::KeyD, true)]
        } else {
            &[]
        };
        played.tick(happened)?;
    }
    let error = played.tick(&[]).err().ok_or("tick 60 did not fail")?;
    assert!(
        format!("{error:?}").contains("runtime.system_failed"),
        "the failing brick stops the game: {error:?}"
    );
    let written = played.game.record(&path)?;
    assert_eq!(written["ticks"], json!(60));
    let text = std::fs::read_to_string(&path)?;
    let last = text.lines().last().ok_or("empty recording")?;
    assert_eq!(last, "{\"end\":60,\"failed\":\"runtime.system_failed\"}");

    // Replayed with the fault, the failure comes back in its own tick: the
    // same end, with the error named.
    let order = Order::parse(&json!({ "file": path.display().to_string() }))?;
    let (mut faulty, _session) = retro::open_faulty("walk", AdapterOverride::Auto, 60)?;
    let result = replay::replay(&mut faulty, None, &order, || false)?;
    assert_eq!(result["tick"], json!(60));
    assert_eq!(result["same_end"], json!(true));
    assert_eq!(result["failed"], json!("runtime.system_failed"));

    // Replayed without it — the bug is fixed — the end differs, a result and
    // not an error.
    let (mut fixed, _session) = retro::open("walk", AdapterOverride::Auto)?;
    let result = replay::replay(&mut fixed, None, &order, || false)?;
    assert_eq!(result["tick"], json!(60));
    assert_eq!(result["same_end"], json!(false));
    assert!(result.get("failed").is_none());
    Ok(())
}

#[test]
fn a_wrong_call_of_replay_fails_with_a_code() -> Result<(), Failure> {
    // Arguments are checked before a session is opened.
    let missing_game = retro::replay_game("walk", AdapterOverride::Auto, "x", None, &[2], None)
        .err()
        .ok_or("`frames` without `out` played")?;
    assert_eq!(missing_game.code, "replay.invalid_args");
    let unknown = retro::replay_game("nope", AdapterOverride::Auto, "x", None, &[], None)
        .err()
        .ok_or("an unknown game played")?;
    assert_eq!(unknown.code, "replay.invalid_args");

    // A file that cannot be read, and one whose first line is broken.
    let unreadable = retro::replay_game(
        "walk",
        AdapterOverride::Auto,
        "no-such-recording.jsonl",
        None,
        &[],
        None,
    )
    .err()
    .ok_or("a missing recording played")?;
    assert_eq!(unreadable.code, "io.failed");
    let broken = place("broken");
    std::fs::write(&broken, "{\"recording\":2}\n{\"end\":3}\n")?;
    let bad = retro::replay_game(
        "walk",
        AdapterOverride::Auto,
        &broken.display().to_string(),
        None,
        &[],
        None,
    )
    .err()
    .ok_or("a broken recording played")?;
    assert_eq!(bad.code, "replay.invalid_file");
    assert!(
        bad.message.contains(":1:"),
        "the broken line is named: {}",
        bad.message
    );
    Ok(())
}

/// A short recording of `walk`: walking for four ticks, then standing still
/// until tick 10.
fn record_small(out: &Path) -> Result<(), Failure> {
    let (mut runtime, _session) = retro::open("walk", AdapterOverride::Auto)?;
    let key = |pressed: bool, changed: bool| DeviceInput::Key {
        key: "KeyD",
        pressed,
        changed,
    };
    for tick in 1..=10u64 {
        let input = match tick {
            1 => vec![key(true, true)],
            2..=4 => vec![key(true, false)],
            5 => vec![key(false, true)],
            _ => vec![],
        };
        retro::press(&mut runtime, &input)?;
        runtime.step()?;
    }
    runtime.record(out)?;
    Ok(())
}

/// The frame entries of a replay result hold paths that differ per `out`.
/// Everything else must be identical however the replay is asked.
fn without_paths(mut value: Value) -> Value {
    if let Some(frames) = value["frames"].as_array_mut() {
        for frame in frames.iter_mut() {
            if let Some(frame) = frame.as_object_mut() {
                frame.remove("path");
            }
        }
    }
    value
}

#[test]
fn every_way_to_ask_replays_the_same() -> Result<(), Failure> {
    let file = place("ways");
    record_small(&file)?;
    let frames = [4u64, 8];
    let ask = |out: &PathBuf| {
        json!({
            "file": file.display().to_string(),
            "frames": frames,
            "out": out.display().to_string(),
        })
    };

    // Through the suite's own command set, the same parsing and dispatch the
    // binary runs; the binary itself is exercised by the windowed scenario.
    let out_cli = place("ways-cli");
    let cli = commands::replay(
        [
            "--game",
            "walk",
            "--file",
            &file.display().to_string(),
            "--frames",
            "4,8",
            "--out",
            &out_cli.display().to_string(),
        ]
        .iter()
        .map(OsString::from),
    )?;

    // Through JSON-RPC.
    let out_rpc = place("ways-rpc");
    let (recorded, session) = retro::open("walk", AdapterOverride::Auto)?;
    let handle = SessionHandle::start_with_pictures(recorded, retro::camera(session));
    let rpc = handle.dispatch(&Request::new("replay", ask(&out_rpc)))?;
    handle.shutdown()?;

    // Through MCP.
    let out_mcp = place("ways-mcp");
    let (recorded, session) = retro::open("walk", AdapterOverride::Auto)?;
    let handle = SessionHandle::start_with_pictures(recorded, retro::camera(session));
    let mut input: Vec<u8> = Vec::new();
    input.extend_from_slice(
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{},\"clientInfo\":{\"name\":\"proof\",\"version\":\"1\"}}}\n",
    );
    input.extend_from_slice(
        format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"eng_replay\",\"arguments\":{}}}}}\n",
            ask(&out_mcp)
        )
        .as_bytes(),
    );
    let mut output = Vec::new();
    mcp::serve_stdio(Some(&handle), std::io::Cursor::new(input), &mut output)?;
    let answers: Vec<Value> = String::from_utf8(output)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let asked = answers
        .iter()
        .find(|line| line["id"] == 2)
        .ok_or("no MCP answer")?;
    let mcp_answer = asked["result"]["structuredContent"].clone();

    assert_eq!(
        without_paths(cli.clone()),
        without_paths(rpc.clone()),
        "CLI vs JSON-RPC"
    );
    assert_eq!(
        without_paths(rpc.clone()),
        without_paths(mcp_answer),
        "JSON-RPC vs MCP"
    );
    assert_eq!(cli["same_end"], json!(true));
    // The files are the same, byte for byte.
    for frame in frames {
        let name = format!("frame-{frame:06}.png");
        let one = std::fs::read(out_cli.join(&name))?;
        assert_eq!(
            std::fs::read(out_rpc.join(&name))?,
            one,
            "{name}: CLI vs JSON-RPC"
        );
        assert_eq!(
            std::fs::read(out_mcp.join(&name))?,
            one,
            "{name}: CLI vs MCP"
        );
    }
    Ok(())
}

#[test]
fn wrong_replay_calls_fail_with_codes() -> Result<(), Failure> {
    fn parsed(args: &[&str]) -> Option<String> {
        commands::replay(args.iter().map(OsString::from))
            .err()
            .map(|error| error.code)
    }
    for (args, code) in [
        (&[][..], "replay.invalid_args"),
        (&["--game", "walk"][..], "replay.invalid_args"),
        (&["--file", "x"][..], "replay.invalid_args"),
        (&["--game", "walk", "--file"][..], "replay.invalid_args"),
        (
            &["--game", "nope", "--file", "x"][..],
            "replay.invalid_args",
        ),
        (
            &["--game", "walk", "--file", "x", "--until", "nope"][..],
            "replay.invalid_args",
        ),
        (
            &["--game", "walk", "--file", "x", "--frames", "2"][..],
            "replay.invalid_args",
        ),
        (
            &[
                "--game", "walk", "--file", "x", "--frames", "2,x", "--out", "s",
            ][..],
            "capture.invalid_frames",
        ),
        (
            &["--game", "walk", "--file", "x", "--bogus"][..],
            "replay.invalid_args",
        ),
    ] {
        assert_eq!(parsed(args).as_deref(), Some(code), "{args:?}");
    }
    Ok(())
}

#[test]
fn a_replay_shows_the_recorded_pictures() -> Result<(), Failure> {
    use eng_control::{capture, png};
    use std::fs;
    use testing_suite::gallery::{self, Files};

    let folder = place("gallery");
    let project = folder.join("game");
    let recording = folder.join("run.jsonl");
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../projects/gallery");
    for path in [
        "game.toml",
        "assets.json",
        "scenes/gallery.scene.json",
        "art/hero.png",
        "art/tiles.png",
        "art/small.png",
        "models/crate.glb",
        "sounds/jump.wav",
    ] {
        let target = project.join(path);
        fs::create_dir_all(target.parent().ok_or("no parent")?)?;
        fs::copy(shipped.join(path), target)?;
    }
    let (mut game, session) =
        gallery::open(Files::Project(project.clone()), AdapterOverride::Auto)?;
    let mut camera = retro::camera(session);
    game.step()?;
    game.draw()?;
    let before = png::encode(&camera()?);
    fs::write(
        project.join("art/hero.png"),
        png::encode(&capture::Picture {
            width: 96,
            height: 24,
            rgba: [255, 0, 0, 255].repeat(96 * 24),
        }),
    )?;
    assert_eq!(game.reload(false)?["from_tick"], 2);
    game.step()?;
    game.draw()?;
    let after = png::encode(&camera()?);
    assert!(before != after);
    game.record(&recording)?;
    let entities = game.runtime().inspect()?;
    let scene = project.join("scenes/gallery.scene.json");
    let mut edited_scene: Value = serde_json::from_str(&fs::read_to_string(&scene)?)?;
    edited_scene["entities"][2]["values"]["x"] = json!(5.0);
    fs::write(scene, edited_scene.to_string())?;
    drop(camera);
    drop(game);
    let (mut edited, session) =
        gallery::open(Files::Project(project.clone()), AdapterOverride::Auto)?;
    fs::remove_dir_all(&project)?;
    let order = Order::parse(&json!({"file":recording,"until":1}))?;
    replay::replay(&mut edited, None, &order, || false)?;
    let mut camera = retro::camera(session);
    edited.draw()?;
    assert!(png::encode(&camera()?) == before);
    edited.step()?;
    assert_eq!(edited.runtime().inspect()?, entities);
    edited.draw()?;
    assert!(png::encode(&camera()?) == after);
    drop(camera);
    drop(edited);

    let out = folder.join("frames");
    let result = commands::replay(
        [
            "--game",
            "gallery",
            "--file",
            recording.to_str().ok_or("path")?,
            "--frames",
            "1,2",
            "--out",
            out.to_str().ok_or("path")?,
        ]
        .into_iter()
        .map(OsString::from),
    )?;
    assert_eq!(result["same_end"], true);
    assert!(fs::read(out.join("frame-000001.png"))? == before);
    assert!(fs::read(out.join("frame-000002.png"))? == after);
    fs::remove_dir_all(folder)?;
    Ok(())
}

#[test]
fn gallery_uses_project_or_pack_only_without_pins() -> Result<(), Failure> {
    use std::fs;
    let folder = place("fallback");
    fs::create_dir_all(&folder)?;
    let recording = folder.join("legacy.jsonl");
    fs::write(&recording, "{\"recording\":1}\n{\"end\":1}\n")?;
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../projects/gallery");
    let pack = folder.join("gallery.pack");
    let ask = |option: &str, path: &Path| {
        commands::replay(
            [
                "--game".into(),
                "gallery".into(),
                "--file".into(),
                recording.clone().into_os_string(),
                option.into(),
                path.as_os_str().to_owned(),
            ]
            .into_iter(),
        )
    };
    assert_eq!(ask("--project", &project)?["tick"], 1);
    let source = eng_assets::Folder::new(&project)?;
    let loaded = eng_control::assets::Project::open(&source, None)?;
    fs::write(&pack, loaded.revision.pack())?;
    assert_eq!(ask("--pack", &pack)?["tick"], 1);
    let (game, _session) = testing_suite::gallery::open(
        testing_suite::gallery::Files::Pack(pack.clone()),
        AdapterOverride::Auto,
    )?;
    game.record(&recording)?;
    fs::remove_file(&pack)?;
    assert_eq!(ask("--pack", &pack)?["same_end"], true);
    fs::remove_dir_all(folder)?;
    Ok(())
}
