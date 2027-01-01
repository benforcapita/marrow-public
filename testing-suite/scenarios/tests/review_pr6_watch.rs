use std::fs;
use std::path::{Path, PathBuf};

use eng_assets::{Folder, ProjectPath, Snapshot, Watch, load};
use eng_control::capture::Picture;
use eng_control::png;
use eng_control::recording::Recorded;
use eng_gpu::{AdapterOverride, Mode, Session};
use serde_json::{Value, json};
use testing_suite::commands::parse_play;
use testing_suite::gallery::{self, Files, Watcher};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

const BLUE: [u8; 4] = [0x3B, 0x5D, 0xC9, 0xFF];
const RED: [u8; 4] = [0xB1, 0x3E, 0x53, 0xFF];
const SHIRT: (usize, usize) = (112, 127);

struct FolderProject(PathBuf);

impl FolderProject {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-pr6-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root)?;
        fs::write(root.join("game.toml"), "original")?;
        Ok(Self(root))
    }

    fn watch(&self) -> Test<Watch> {
        let folder = Folder::new(&self.0)?;
        let mut snapshot = Snapshot::new(&folder)?;
        snapshot.read(&ProjectPath::parse("game.toml")?)?;
        let items = load(&mut snapshot)?;
        let revision = snapshot.seal(items)?;
        Ok(Watch::new(folder, revision.asked())?)
    }
}

impl Drop for FolderProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn reported_once(watch: &mut Watch) -> Test {
    assert_eq!(
        [watch.poll()?, watch.poll()?, watch.poll()?],
        [false, true, false]
    );
    Ok(())
}

#[test]
fn pr6_file_written_in_two_parts_is_reported_once() -> Test {
    let project = FolderProject::new("parts")?;
    let mut watch = project.watch()?;
    let file = project.0.join("game.toml");
    fs::write(&file, "first")?;
    let partial = watch.poll()?;
    fs::write(&file, "first and second")?;
    assert_eq!(
        [partial, watch.poll()?, watch.poll()?],
        [false, false, true]
    );
    assert!(!watch.poll()?);
    Ok(())
}

#[test]
fn pr6_delete_and_rename_save_is_reported_once() -> Test {
    let project = FolderProject::new("rename")?;
    let mut watch = project.watch()?;
    let file = project.0.join("game.toml");
    let replacement = project.0.join("game.tmp");
    fs::write(&replacement, "replacement")?;
    fs::remove_file(&file)?;
    assert!(!watch.poll()?);
    fs::rename(replacement, file)?;
    reported_once(&mut watch)
}

#[test]
fn pr6_missing_file_that_appears_is_reported() -> Test {
    let project = FolderProject::new("missing")?;
    let mut watch = project.watch()?;
    fs::write(project.0.join("assets.json"), r#"{"schema_version":1}"#)?;
    reported_once(&mut watch)
}

#[test]
fn pr6_new_scene_file_is_reported() -> Test {
    let project = FolderProject::new("scene")?;
    fs::create_dir(project.0.join("scenes"))?;
    let mut watch = project.watch()?;
    fs::write(project.0.join("scenes/new.scene.json"), "{}")?;
    reported_once(&mut watch)
}

#[test]
fn pr6_quick_succession_waits_until_two_polls_agree() -> Test {
    let project = FolderProject::new("burst")?;
    let mut watch = project.watch()?;
    fs::write(project.0.join("game.toml"), "1")?;
    assert!(!watch.poll()?);
    fs::write(project.0.join("game.toml"), "22")?;
    assert!(!watch.poll()?);
    fs::write(project.0.join("game.toml"), "333")?;
    assert!(!watch.poll()?);
    assert!(watch.poll()?);
    assert!(!watch.poll()?);
    Ok(())
}

#[test]
fn pr6_watch_is_a_flag_without_a_value() {
    let dir = env!("CARGO_MANIFEST_DIR");
    assert_eq!(
        parse_play(["--game", "gallery", "--project", dir, "--watch"]).map(|order| order.watch),
        Ok(true)
    );
}

#[test]
fn pr6_watching_a_pack_is_refused() -> Test {
    let refused = parse_play(["--game", "gallery", "--pack", "gallery.pack", "--watch"])
        .err()
        .ok_or("watches a pack")?;
    assert_eq!(refused.code, "play.invalid_args");
    assert!(refused.message.contains("A pack is never watched"));
    Ok(())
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

struct Gallery(PathBuf);

impl Gallery {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-review-play-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../projects/gallery"),
            &root,
        )?;
        Ok(Self(root))
    }
}

impl Drop for Gallery {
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
    fn play(project: &Gallery) -> Test<Self> {
        let session = Session::create(
            &Mode::Offscreen {
                width: 1,
                height: 1,
            },
            AdapterOverride::Auto,
        )?;
        let (game, watcher) =
            gallery::start(Files::Project(project.0.clone()), true, &session.access())?;
        Ok(Self {
            game,
            watcher: watcher.ok_or("nothing is watched")?,
            session,
            printed: Vec::new(),
        })
    }

    fn turns(&mut self, count: u32) -> Test {
        for _ in 0..count {
            self.watcher.follow(&mut self.game, &mut self.printed);
            self.game.step()?;
        }
        Ok(())
    }

    fn shirt(&mut self) -> Test<[u8; 4]> {
        self.game.draw()?;
        let picture = self.session.picture()?;
        let at = (SHIRT.1 * picture.width as usize + SHIRT.0) * 4;
        Ok(picture.rgba.get(at..at + 4).ok_or("outside")?.try_into()?)
    }
}

fn red_hero() -> Vec<u8> {
    png::encode(&Picture {
        width: 96,
        height: 24,
        rgba: RED.repeat(96 * 24),
    })
}

#[test]
fn pr6_edit_is_published_within_90_ticks() -> Test {
    let project = Gallery::new("edit")?;
    let mut host = HostLoop::play(&project)?;
    host.turns(1)?;
    assert_eq!(host.shirt()?, BLUE);
    fs::write(project.0.join("art/hero.png"), red_hero())?;
    host.turns(90)?;
    assert_eq!(host.shirt()?, RED);
    Ok(())
}

#[test]
fn pr6_broken_edit_prints_one_line_and_goes_on() -> Test {
    let project = Gallery::new("broken")?;
    let mut host = HostLoop::play(&project)?;
    host.turns(1)?;
    fs::write(project.0.join("art/hero.png"), "broken")?;
    host.turns(300)?;
    let lines: Vec<Value> = std::str::from_utf8(&host.printed)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["code"], json!("asset.invalid_data"));
    assert_eq!(host.shirt()?, BLUE);
    Ok(())
}
