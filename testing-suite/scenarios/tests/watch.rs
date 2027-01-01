use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use eng_control::capture::Picture;
use eng_control::recording::{HISTORY_FULL, Recorded};
use eng_control::{EngineError, png};
use eng_core::InspectValue;
use eng_gpu::{AdapterOverride, Mode, Session};
use serde_json::{Value, json};
use testing_suite::commands::{self, parse_play};
use testing_suite::gallery::{self, Files, Watcher};

type Failure = Box<dyn std::error::Error>;
type Test<T = ()> = Result<T, Failure>;

const BLUE: [u8; 4] = [0x3B, 0x5D, 0xC9, 0xFF];
const RED: [u8; 4] = [0xB1, 0x3E, 0x53, 0xFF];
const SHIRT: (usize, usize) = (112, 127);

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

fn red_hero() -> Vec<u8> {
    png::encode(&Picture {
        width: 96,
        height: 24,
        rgba: RED.repeat(96 * 24),
    })
}

fn printed_in_the_window(rejected: EngineError) -> Test<Value> {
    let mut printed = Vec::new();
    gallery::print_rejection(rejected, &mut printed);
    Ok(serde_json::from_slice(&printed)?)
}

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let root = std::env::temp_dir().join(format!("marrow-play-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = Self(root);
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../projects/gallery"),
            &project.0,
        )?;
        Ok(project)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> Test {
        Ok(fs::write(self.0.join(name), bytes)?)
    }

    fn replace(&self, name: &str, old: &str, new: &str) -> Test {
        let text = fs::read_to_string(self.0.join(name))?;
        assert!(text.contains(old), "{name} has no {old}");
        self.write(name, text.replace(old, new))
    }

    fn rename(&self, from: &str, to: &str) -> Test {
        Ok(fs::rename(self.0.join(from), self.0.join(to))?)
    }

    fn play(&self) -> Test<HostLoop> {
        let size = Mode::Offscreen {
            width: 1,
            height: 1,
        };
        let session = Session::create(&size, AdapterOverride::Auto)?;
        let (game, watcher) =
            gallery::start(Files::Project(self.0.clone()), true, &session.access())?;
        Ok(HostLoop {
            game,
            watcher: watcher.ok_or("nothing is watched")?,
            session,
            printed: Vec::new(),
        })
    }

    fn play_recorded(&self, file: &str) -> Test<HostLoop> {
        let mut host = self.play()?;
        host.watcher = host.watcher.recording(Some(self.0.join(file)));
        Ok(host)
    }

    fn move_hero(&self, from: &str, to: &str) -> Test {
        self.replace(
            "scenes/gallery.scene.json",
            &format!("\"x\": {from}"),
            &format!("\"x\": {to}"),
        )
    }

    fn saved_before_restart(&self, file: &str, ticks: u64) -> Value {
        json!({
            "recording": { "path": self.0.join(file), "ticks": ticks },
            "message": "An edited file needs a restart. This recording holds the run before it.",
        })
    }

    fn replay(&self, file: &str) -> Test<Value> {
        let file = self.0.join(file).into_os_string();
        let args = ["--game", "gallery", "--file"].map(OsString::from);
        Ok(commands::replay(args.into_iter().chain([file]))?)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct HostLoop {
    game: Recorded,
    watcher: Watcher,
    session: Session,
    printed: Vec<u8>,
}

impl HostLoop {
    fn turns(&mut self, count: u32) -> Test {
        for _ in 0..count {
            self.watcher.follow(&mut self.game, &mut self.printed);
            self.game.step()?;
        }
        Ok(())
    }

    fn tick(&self) -> u64 {
        self.game.runtime().tick().0
    }

    fn shirt(&mut self) -> Test<[u8; 4]> {
        self.game.draw()?;
        let picture = self.session.picture()?;
        let at = (SHIRT.1 * picture.width as usize + SHIRT.0) * 4;
        let pixel = picture.rgba.get(at..at + 4).ok_or("outside the picture")?;
        Ok(pixel.try_into()?)
    }

    fn printed(&self) -> Test<Vec<Value>> {
        std::str::from_utf8(&self.printed)?
            .lines()
            .map(|line| Ok(serde_json::from_str(line)?))
            .collect()
    }

    fn rejections(&self) -> Test<Vec<(Value, Value)>> {
        std::str::from_utf8(&self.printed)?
            .lines()
            .map(|line| {
                let error: Value = serde_json::from_str(line)?;
                Ok((error["code"].clone(), error["file"].clone()))
            })
            .collect()
    }
}

#[test]
fn watch_is_a_flag_without_a_value() {
    let dir = env!("CARGO_MANIFEST_DIR");
    assert_eq!(
        parse_play(["--game", "gallery", "--project", dir, "--watch"]).map(|order| order.watch),
        Ok(true)
    );
    assert_eq!(
        parse_play(["--game", "gallery", "--project", dir]).map(|order| order.watch),
        Ok(false)
    );
}

#[test]
fn watching_a_pack_is_refused() -> Test {
    let refused = parse_play(["--game", "gallery", "--pack", "gallery.pack", "--watch"])
        .err()
        .ok_or("watches a pack")?;
    assert_eq!(refused.code, "play.invalid_args");
    assert!(
        refused.message.contains("A pack is never watched"),
        "{}",
        refused.message
    );
    Ok(())
}

#[test]
fn a_wrong_call_to_play_files_says_what_is_wrong() -> Test {
    for (args, problem) in [
        (&["gallery"][..], "needs --project or --pack"),
        (&["gallery", "--watch"], "needs --project or --pack"),
        (
            &["gallery", "--project", "a", "--pack", "b"],
            "two sets of files",
        ),
        (
            &["gallery", "--project", "a", "--watch", "--watch"],
            "--watch once",
        ),
        (
            &["gallery", "--project", "a", "--fail-at", "5"],
            "--fail-at",
        ),
        (&["flat", "--project", "a"], "has no files"),
        (&["flat", "--watch"], "has no files"),
    ] {
        let refused = parse_play([&["--game"], args].concat())
            .err()
            .ok_or_else(|| format!("took {args:?}"))?;
        assert_eq!(refused.code, "play.invalid_args", "{args:?}");
        assert!(
            refused.message.contains(problem),
            "{args:?}: {}",
            refused.message
        );
    }
    Ok(())
}

#[test]
fn only_the_flag_starts_a_watcher() -> Test {
    let project = Project::new("unwatched")?;
    let session = Session::create(&Mode::Dormant, AdapterOverride::None)?;
    let files = Files::Project(project.0.clone());
    let (_, watcher) = gallery::start(files, false, &session.access())?;
    assert!(watcher.is_none());
    Ok(())
}

#[test]
fn an_edit_is_published_within_90_ticks() -> Test {
    let project = Project::new("edit")?;
    let mut host = project.play()?;
    host.turns(1)?;
    assert_eq!(host.shirt()?, BLUE);
    project.write("art/hero.png", red_hero())?;
    host.turns(90)?;
    assert_eq!((host.tick(), host.shirt()?), (91, RED));
    assert_eq!(host.rejections()?, []);
    Ok(())
}

#[test]
fn a_broken_edit_prints_one_line_and_goes_on() -> Test {
    let project = Project::new("broken")?;
    let mut host = project.play()?;
    host.turns(1)?;
    project.write("art/hero.png", "broken")?;
    host.turns(300)?;
    let rejected = [(json!("asset.invalid_data"), json!("art/hero.png"))];
    assert_eq!(host.rejections()?, rejected);
    assert_eq!((host.tick(), host.shirt()?), (301, BLUE));
    project.write("art/hero.png", red_hero())?;
    host.turns(90)?;
    assert_eq!(host.shirt()?, RED);
    assert_eq!(host.rejections()?, rejected);
    Ok(())
}

#[test]
fn a_changed_scene_restarts_the_world() -> Test {
    let project = Project::new("scene")?;
    let mut host = project.play()?;
    host.turns(1)?;
    project.replace("scenes/gallery.scene.json", "\"x\": -1.5", "\"x\": -2.5")?;
    host.turns(90)?;
    assert!(host.tick() < 90, "still in the old world");
    let entities = host.game.runtime().inspect()?;
    let hero = entities.iter().find(|entity| entity.kind == "hero");
    assert_eq!(
        hero.and_then(|hero| hero.values.get("x")),
        Some(&InspectValue::F32(-2.5))
    );
    project.replace("scenes/gallery.scene.json", "\"x\": -2.5", "\"x\": -1.5")?;
    project.write("art/hero.png", red_hero())?;
    host.turns(90)?;
    assert_eq!(host.shirt()?, RED);
    assert_eq!(host.rejections()?, []);
    Ok(())
}

#[test]
fn a_restart_keeps_the_recording_of_the_ticks_before_it() -> Test {
    let project = Project::new("kept")?;
    let mut host = project.play_recorded("run.jsonl")?;
    host.turns(1)?;
    project.move_hero("-1.5", "-2.5")?;
    host.turns(90)?;
    let after = host.tick();
    assert!(after < 90, "still in the old world");
    host.game.record(&project.0.join("run.jsonl"))?;
    let before = 91 - after;
    assert_eq!(
        host.printed()?,
        [project.saved_before_restart("run.1.jsonl", before)]
    );
    for (file, ticks) in [("run.1.jsonl", before), ("run.jsonl", after)] {
        let replayed = project.replay(file)?;
        assert_eq!(
            (&replayed["tick"], &replayed["same_end"]),
            (&json!(ticks), &json!(true)),
            "{file}: {replayed}"
        );
    }
    Ok(())
}

#[test]
fn each_restart_saves_under_a_name_that_is_free() -> Test {
    let project = Project::new("names")?;
    project.write("run.1", "mine")?;
    let mut host = project.play_recorded("run")?;
    host.turns(1)?;
    project.move_hero("-1.5", "-2.5")?;
    host.turns(90)?;
    let first = 91 - host.tick();
    project.move_hero("-2.5", "-3.5")?;
    host.turns(90)?;
    let second = 181 - first - host.tick();
    assert_eq!(
        host.printed()?,
        [
            project.saved_before_restart("run.2", first),
            project.saved_before_restart("run.3", second),
        ]
    );
    assert_eq!(fs::read_to_string(project.0.join("run.1"))?, "mine");
    Ok(())
}

#[test]
fn a_recording_that_cannot_be_saved_stops_the_restart() -> Test {
    let project = Project::new("unsaved")?;
    project.write("blocked", "a file, not a folder")?;
    let mut host = project.play_recorded("blocked/run.jsonl")?;
    host.turns(1)?;
    project.move_hero("-1.5", "-2.5")?;
    host.turns(90)?;
    assert_eq!(host.tick(), 91);
    let printed = host.rejections()?;
    assert_eq!(printed.len(), 1, "{printed:?}");
    assert_eq!(printed[0].0, "io.failed");
    Ok(())
}

#[test]
fn a_restart_that_fails_leaves_one_recording_of_its_world() -> Test {
    let project = Project::new("refused")?;
    let game = fs::read_to_string(project.0.join("game.toml"))?;
    let mut host = project.play_recorded("run.jsonl")?;
    host.turns(1)?;
    project.write(
        "game.toml",
        format!("{game}\n[bricks.input]\nversion = \"1.0.0\"\n"),
    )?;
    host.turns(90)?;
    assert_eq!(host.tick(), 91);
    assert_eq!(
        host.rejections()?.last(),
        Some(&(json!("reload.rebuild_needed"), json!("game.toml")))
    );
    project.write("game.toml", game)?;
    project.move_hero("-1.5", "-2.5")?;
    host.turns(90)?;
    let before = 181 - host.tick();
    assert!(before > 91, "still in the old world");
    assert_eq!(
        host.printed()?.last(),
        Some(&project.saved_before_restart("run.1.jsonl", before))
    );
    assert!(!project.0.join("run.2.jsonl").exists());
    Ok(())
}

#[test]
fn a_file_that_a_rejected_edit_needed_is_noticed_when_it_appears() -> Test {
    let project = Project::new("appears")?;
    let mut host = project.play()?;
    host.turns(1)?;
    project.replace("assets.json", "art/hero.png", "art/new.png")?;
    host.turns(90)?;
    let rejected = [(json!("asset.missing_file"), json!("assets.json"))];
    assert_eq!(host.rejections()?, rejected);
    project.write("art/new.png", red_hero())?;
    host.turns(90)?;
    assert_eq!(host.shirt()?, RED);
    assert_eq!(host.rejections()?, rejected);
    Ok(())
}

#[test]
fn a_name_in_the_wrong_case_is_rejected_once_until_it_is_corrected() -> Test {
    let project = Project::new("case")?;
    let mut host = project.play()?;
    host.turns(1)?;
    project.rename("art/hero.png", "art/Hero.png")?;
    host.turns(300)?;
    let rejected = [(json!("asset.missing_file"), json!("assets.json"))];
    assert_eq!(host.rejections()?, rejected);
    assert_eq!(host.shirt()?, BLUE);
    project.rename("art/Hero.png", "art/hero.png")?;
    project.write("art/hero.png", red_hero())?;
    host.turns(90)?;
    assert_eq!(host.shirt()?, RED);
    assert_eq!(host.rejections()?, rejected);
    Ok(())
}

#[test]
fn a_reference_in_the_wrong_case_is_rejected_once() -> Test {
    let project = Project::new("reference")?;
    let mut host = project.play()?;
    host.turns(1)?;
    project.replace("assets.json", "art/hero.png", "art/Hero.png")?;
    host.turns(300)?;
    let rejected = [(json!("asset.missing_file"), json!("assets.json"))];
    assert_eq!(host.rejections()?, rejected);
    project.replace("assets.json", "art/Hero.png", "art/hero.png")?;
    project.write("art/hero.png", red_hero())?;
    host.turns(90)?;
    assert_eq!(host.shirt()?, RED);
    assert_eq!(host.rejections()?, rejected);
    Ok(())
}

#[test]
fn a_folder_that_cannot_be_listed_is_reported_once_until_it_can() -> Test {
    let project = Project::new("listing")?;
    let mut host = project.play()?;
    host.turns(1)?;
    project.write("scenes/100%.scene.json", "{}")?;
    host.turns(300)?;
    let rejected = host.rejections()?;
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    fs::remove_file(project.0.join("scenes/100%.scene.json"))?;
    project.write("art/hero.png", red_hero())?;
    host.turns(90)?;
    assert_eq!(host.shirt()?, RED);
    assert_eq!(host.rejections()?, rejected);
    Ok(())
}

#[test]
fn a_full_history_tells_the_window_to_close_and_play_again() -> Test {
    let refused = EngineError::session_state(HISTORY_FULL, "Too much.", "Use reload --restart.");
    assert_eq!(
        printed_in_the_window(refused)?,
        json!({
            "code": "reload.history_full",
            "message": "Too much.",
            "hint": "Close this window, then run play --watch again to start a new history.",
        })
    );
    Ok(())
}

#[test]
fn any_other_rejection_keeps_its_own_hint_in_the_window() -> Test {
    let broken = EngineError::project("asset.invalid_data", "Broken.", "Save it as PNG.");
    assert_eq!(
        printed_in_the_window(broken.clone())?,
        serde_json::to_value(broken)?
    );
    Ok(())
}
