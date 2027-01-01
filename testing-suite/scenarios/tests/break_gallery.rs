use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use eng_control::capture::Picture;
use eng_control::png;
use eng_control::recording::Recorded;
use eng_control::replay::{Order, replay};
use eng_gpu::{AdapterOverride, Mode, Session};
use serde_json::{Value, json};
use testing_suite::gallery::{self, Files, Watcher};

type Failure = Box<dyn std::error::Error>;
type Test<T = ()> = Result<T, Failure>;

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

fn flat(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    png::encode(&Picture {
        width,
        height,
        rgba: color.repeat(width as usize * height as usize),
    })
}

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Test<Self> {
        let root =
            std::env::temp_dir().join(format!("marrow-break-gallery-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = Self(root);
        copy(&shipped(), &project.root())?;
        Ok(project)
    }

    fn root(&self) -> PathBuf {
        self.0.join("game")
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> Test {
        Ok(fs::write(self.root().join(name), bytes)?)
    }

    fn manifest(&self, edit: impl FnOnce(&mut Value)) -> Test {
        let mut assets: Value =
            serde_json::from_slice(&fs::read(self.root().join("assets.json"))?)?;
        edit(&mut assets);
        self.write("assets.json", assets.to_string())
    }

    fn model(&self, edit: impl FnOnce(&mut Value, &mut Vec<u8>)) -> Test {
        let bytes = fs::read(self.root().join("models/crate.glb"))?;
        let length = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
        let mut doc: Value = serde_json::from_slice(&bytes[20..20 + length])?;
        let mut bin = bytes[28 + length..].to_vec();
        edit(&mut doc, &mut bin);
        doc["buffers"][0]["byteLength"] = json!(bin.len());
        bin.resize(bin.len().next_multiple_of(4), 0);
        let mut text = doc.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut out = b"glTF\x02\0\0\0".to_vec();
        out.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(text);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin);
        self.write("models/crate.glb", out)
    }

    fn open(&self) -> Test<Game> {
        Game::open(&self.root())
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
    fn open(root: &Path) -> Test<Self> {
        let (recorded, session) =
            gallery::open(Files::Project(root.to_path_buf()), AdapterOverride::Auto)?;
        Ok(Self { recorded, session })
    }

    fn at(root: &Path, tick: u32) -> Test<Vec<u8>> {
        let mut game = Self::open(root)?;
        game.steps(tick)?;
        game.picture()
    }

    fn steps(&mut self, count: u32) -> Test {
        for _ in 0..count {
            self.recorded.step()?;
        }
        Ok(())
    }

    fn picture(&mut self) -> Test<Vec<u8>> {
        self.recorded.draw()?;
        Ok(self.session.picture()?.rgba)
    }

    fn reload(&mut self, state: &str, what: &str) -> Test {
        let answer = self.recorded.reload(state == "restarted")?;
        assert_eq!(answer["state"], state, "{what}: {answer}");
        Ok(())
    }
}

type Edit = fn(&Project) -> Test;

const EDITS: [(&str, Edit); 10] = [
    ("the hero's image", |project| {
        project.write("art/hero.png", flat(96, 24, RED))
    }),
    ("the hero's image in another size", |project| {
        project.write("art/hero.png", flat(200, 57, RED))
    }),
    ("the tiles", |project| {
        project.write("art/tiles.png", flat(64, 16, RED))
    }),
    ("the letters", |project| {
        project.write("art/small.png", flat(96, 48, RED))
    }),
    ("the cells of the map", |project| {
        project.manifest(|assets| {
            if let Some(cells) = assets["maps"]["room"]["cells"].as_array_mut() {
                cells.reverse();
            }
        })
    }),
    ("the shape of the map", |project| {
        project.manifest(|assets| {
            assets["maps"]["room"]["columns"] = json!(9);
            assets["maps"]["room"]["rows"] = json!(14);
        })
    }),
    ("the frames of the sprite", |project| {
        project.manifest(|assets| assets["sprites"]["hero/run"]["pivot_y"] = json!(4))
    }),
    ("the cells of the font", |project| {
        project.manifest(|assets| assets["fonts"]["small"]["cell_width"] = json!(3))
    }),
    ("the shape of the crate", |project| {
        project.model(|doc, _| {
            if let Some(nodes) = doc["nodes"].as_array_mut() {
                for node in nodes {
                    if let Some(fields) = node.as_object_mut() {
                        fields.remove("matrix");
                        fields.insert("scale".into(), json!([0.5, 2.0, 0.5]));
                    }
                }
            }
        })
    }),
    ("the texture of the crate", |project| {
        project.model(|doc, bin| {
            bin.resize(bin.len().next_multiple_of(4), 0);
            let paint = flat(3, 5, RED);
            let view = json!({"buffer":0,"byteOffset":bin.len(),"byteLength":paint.len()});
            bin.extend(paint);
            let index = doc["bufferViews"].as_array().map_or(0, Vec::len);
            if let Some(views) = doc["bufferViews"].as_array_mut() {
                views.push(view);
            }
            doc["images"][0] = json!({"bufferView":index,"mimeType":"image/png"});
        })
    }),
];

#[test]
fn each_edit_shows_from_its_tick_as_in_a_game_started_with_it() -> Test {
    let untouched = [
        Game::at(&shipped(), 1)?,
        Game::at(&shipped(), 2)?,
        Game::at(&shipped(), 3)?,
    ];
    for (index, (what, edit)) in EDITS.iter().enumerate() {
        let project = Project::new(&format!("edit-{index}"))?;
        let mut game = project.open()?;
        game.steps(1)?;
        assert!(game.picture()? == untouched[0], "{what}: another start");
        edit(&project)?;
        game.reload("staged", what)?;
        assert!(
            game.picture()? == untouched[0],
            "{what}: the second drawing of tick 1 differs"
        );
        game.steps(1)?;
        let shown = game.picture()?;
        assert!(shown != untouched[1], "{what}: the edit does not show");
        assert!(
            shown == Game::at(&project.root(), 2)?,
            "{what}: something old is left"
        );
        fs::remove_dir_all(project.root())?;
        copy(&shipped(), &project.root())?;
        game.reload("staged", what)?;
        game.steps(1)?;
        assert!(
            game.picture()? == untouched[2],
            "{what}: the edit is left after it was taken back"
        );
    }
    Ok(())
}

#[test]
fn a_restart_shows_nothing_of_the_old_world() -> Test {
    for (index, (what, edit)) in EDITS.iter().enumerate() {
        let project = Project::new(&format!("restart-{index}"))?;
        let mut game = project.open()?;
        game.steps(1)?;
        game.picture()?;
        edit(&project)?;
        game.reload("restarted", what)?;
        game.steps(1)?;
        assert!(
            game.picture()? == Game::at(&project.root(), 1)?,
            "{what}: something old is left"
        );
    }
    Ok(())
}

#[test]
fn a_replay_over_other_uploads_shows_the_recorded_pictures() -> Test {
    let project = Project::new("replay")?;
    let recording = project.0.join("run.jsonl");
    let mut original = project.open()?;
    original.steps(1)?;
    let mut expected = vec![original.picture()?];
    project.write("art/hero.png", flat(96, 24, RED))?;
    original.reload("staged", "red")?;
    for _ in 0..2 {
        original.steps(1)?;
        expected.push(original.picture()?);
    }
    original.recorded.record(&recording)?;
    for (_, edit) in EDITS {
        edit(&project)?;
    }
    let mut game = project.open()?;
    game.steps(1)?;
    assert!(game.picture()? != expected[0]);
    game.reload("restarted", "before the replay")?;
    fs::remove_dir_all(project.root())?;
    let order = Order::parse(&json!({"file":recording,"until":1}))?;
    replay(&mut game.recorded, None, &order, || false)?;
    let mut shown = vec![game.picture()?];
    for _ in 0..2 {
        game.steps(1)?;
        shown.push(game.picture()?);
    }
    assert!(shown == expected);
    Ok(())
}

#[test]
fn an_item_that_an_entity_draws_cannot_be_reloaded_away() -> Test {
    let removals: [(&str, Edit); 4] = [
        ("a texture", |project| {
            project.model(|doc, _| {
                if let Some(fields) = doc.as_object_mut() {
                    fields.remove("images");
                    fields.remove("textures");
                }
                if let Some(materials) = doc["materials"].as_array_mut() {
                    for material in materials {
                        *material = json!({});
                    }
                }
            })
        }),
        ("a frame", |project| {
            project.manifest(|assets| assets["sprites"]["hero/run"]["frames"] = json!(5))
        }),
        ("a clip", |project| {
            project.manifest(|assets| assets["clips"] = json!({}))
        }),
        ("an image under another name", |project| {
            project.manifest(|assets| {
                assets["images"] =
                    json!({"girl":"art/hero.png","tiles":"art/tiles.png","small":"art/small.png"});
                assets["sprites"]["hero/run"]["image"] = json!("girl");
            })
        }),
    ];
    for (index, (what, edit)) in removals.iter().enumerate() {
        let project = Project::new(&format!("removal-{index}"))?;
        let mut game = project.open()?;
        edit(&project)?;
        game.reload("restart_needed", what)?;
        for _ in 0..40 {
            game.steps(1)?;
            game.picture()?;
        }
    }
    Ok(())
}

struct Window {
    game: Recorded,
    watcher: Watcher,
    session: Session,
    printed: Vec<u8>,
}

impl Window {
    fn open(project: &Project) -> Test<Self> {
        let size = Mode::Offscreen {
            width: 1,
            height: 1,
        };
        let session = Session::create(&size, AdapterOverride::Auto)?;
        let (game, watcher) =
            gallery::start(Files::Project(project.root()), true, &session.access())?;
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
        Ok(picture
            .rgba
            .get(at..at + 4)
            .ok_or("outside the picture")?
            .try_into()?)
    }

    fn codes(&self) -> Test<Vec<String>> {
        std::str::from_utf8(&self.printed)?
            .lines()
            .map(|line| {
                let error: Value = serde_json::from_str(line)?;
                Ok(error["code"].as_str().ok_or("no code")?.to_owned())
            })
            .collect()
    }
}

#[test]
fn an_edit_made_right_after_the_start_is_shown() -> Test {
    let project = Project::new("early")?;
    let mut window = Window::open(&project)?;
    project.write("art/hero.png", flat(96, 24, RED))?;
    window.turns(91)?;
    assert_eq!(window.shirt()?, RED);
    assert!(window.printed.is_empty());
    Ok(())
}

#[test]
fn a_save_that_pauses_half_way_shows_only_its_end() -> Test {
    let project = Project::new("pauses")?;
    let mut window = Window::open(&project)?;
    window.turns(1)?;
    let bytes = flat(96, 24, RED);
    for part in 1..4 {
        project.write("art/hero.png", &bytes[..bytes.len() * part / 4])?;
        window.turns(90)?;
        assert_eq!(window.shirt()?, BLUE, "part {part}");
    }
    project.write("art/hero.png", &bytes)?;
    window.turns(90)?;
    assert_eq!(window.shirt()?, RED);
    assert_eq!(window.codes()?, ["asset.invalid_data"; 3]);
    Ok(())
}

#[test]
fn a_deleted_image_is_reported_once_and_taken_when_it_returns() -> Test {
    let project = Project::new("deleted")?;
    let mut window = Window::open(&project)?;
    window.turns(1)?;
    fs::remove_file(project.root().join("art/hero.png"))?;
    window.turns(300)?;
    assert_eq!(window.shirt()?, BLUE);
    assert_eq!(window.codes()?, ["asset.missing_file"]);
    project.write("art/hero.png", flat(96, 24, RED))?;
    window.turns(90)?;
    assert_eq!(window.shirt()?, RED);
    assert_eq!(window.codes()?, ["asset.missing_file"]);
    Ok(())
}

#[test]
fn an_edit_is_shown_even_when_a_scene_file_appears_during_its_reload() -> Test {
    let project = Project::new("appears")?;
    let large = flat(2048, 2048, BLUE);
    project.manifest(|assets| {
        for index in 0..4 {
            assets["images"][format!("large{index}")] = json!(format!("art/large{index}.png"));
        }
    })?;
    for index in 0..4 {
        project.write(&format!("art/large{index}.png"), &large)?;
    }
    let mut window = Window::open(&project)?;
    let (reloading, finished) = mpsc::channel::<()>();
    let waiting = thread::spawn(move || {
        let wait = Duration::from_millis(1);
        let mut waited = Duration::ZERO;
        while finished.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
            waited += wait;
        }
        waited
    });
    assert_eq!(window.game.reload(false)?["state"], "unchanged");
    drop(reloading);
    let early = waiting.join().ok().ok_or("the wait panicked")? / 10;
    window.turns(1)?;
    project.write("art/hero.png", flat(96, 24, RED))?;
    window.turns(30)?;
    window.turns(29)?;
    assert_eq!(window.game.runtime().tick().0, 60);
    let scene = project.root().join("scenes/new.scene.json");
    let saving = thread::spawn(move || {
        thread::sleep(early.min(Duration::from_secs(5)));
        fs::write(scene, r#"{"schema_version":1,"entities":[]}"#)
    });
    window.turns(1)?;
    assert!(saving.join().is_ok_and(|saved| saved.is_ok()));
    assert_eq!(
        window.codes()?,
        ["asset.unstable"],
        "the save did not fall inside the reload, so this run shows nothing"
    );
    window.turns(600)?;
    assert_eq!(
        window.shirt()?,
        RED,
        "ten seconds later the edit is still not shown"
    );
    Ok(())
}
