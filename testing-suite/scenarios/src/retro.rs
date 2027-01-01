//! The games that show what `render-retro` can do. `flat` is a 2D game: a hero
//! walks through a level, past a crate behind her and one in front of her.
//! [`deep`] is a 3D one, and in [`walk`] keys move the hero. All content is made in
//! Rust, because reading files arrives in step 10.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use eng_assets::{
    AssetError, FIRST_CHARACTER, Font, Image, Items, LAST_CHARACTER, Library, Map, Sprite, share,
};
use eng_brick::{GameManifest, LinkedGame, link};
use eng_control::capture::{self, TakePicture};
use eng_control::recording::Recorded;
use eng_control::replay::{self, Order};
use eng_control::{EngineError, ErrorClass};
use eng_core::{Entity, InspectValue, Me, SystemError, Tick, event};
use eng_gpu::{AdapterOverride, GpuAccess, GpuError, Mode, Picture, Session};
use eng_platform::error::PlatformError;
use eng_platform::input::DeviceInput;
use eng_platform::windowed::adapter_override_from_env;
use render_retro::{self as renderer, DrawMap, DrawSprite, DrawText, Focus, View2d};

use crate::gallery::{self, Files, Watcher};
use crate::gpu::windowed_proof_enabled;
use crate::{deep, walk};
use testing_faulty as faulty;

type Outcome = Result<(), SystemError>;
type Verdict = Result<(), String>;

fn text<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

const GAME: &str = "[bricks.render-retro]\nversion = \"0.1.0\"\n";
const PLAYED: &str =
    "[bricks.input]\nversion = \"0.1.0\"\n[bricks.render-retro]\nversion = \"0.1.0\"\n";
pub(crate) const WHITE: u64 = 0xFFFF_FFFF;
pub const WIDTH: u64 = 320;
pub const HEIGHT: u64 = 180;

/// The colors of the drawings below, by letter.
const INK: &[(char, u32)] = &[
    ('.', 0x0000_0000),
    ('k', 0x1A1C_2CFF),
    ('g', 0x38B7_64FF),
    ('d', 0x2571_79FF),
    ('b', 0x8B5A_3CFF),
    ('n', 0x5D37_2EFF),
    ('y', 0xFFCD_75FF),
    ('r', 0xB13E_53FF),
    ('s', 0xF4B4_8CFF),
    ('u', 0x3B5D_C9FF),
    ('w', 0xF4F4_F4FF),
    ('c', 0x94B0_C2FF),
];
const SKY: u64 = 0x5DC1_EEFF;

fn ink(letter: char) -> u32 {
    INK.iter()
        .find(|(name, _)| *name == letter)
        .map_or(0, |(_, color)| *color)
}

pub(crate) fn paint(rows: &[&str]) -> Image {
    Image {
        width: rows.first().map_or(0, |row| row.len() as u32),
        height: rows.len() as u32,
        rgba: rows
            .iter()
            .flat_map(|row| row.chars().flat_map(|letter| ink(letter).to_be_bytes()))
            .collect(),
    }
}

/// Two steps of 8x12, side by side.
pub(crate) const HERO: &[&str] = &[
    "..rrrr....rrrr..",
    ".rrrrrr..rrrrrr.",
    ".rsksk...rsksk..",
    ".rssss...rssss..",
    "..sss.....sss...",
    ".uuuuu...uuuuu..",
    "suuuuus.suuuuus.",
    "s.uuu.s.s.uuu.s.",
    "..yyy.....yyy...",
    "..u.u.....u.u...",
    "..u..u...u..u...",
    ".kk..kk..kk.kk..",
];

/// Grass, earth and a cloud, 8x8 each.
const TILES: &[&str] = &[
    "ggggggggbbbbbbbb..wwww..",
    "gdggggdgbbnbbbbb.wwwwww.",
    "dbdggdbdbbbbbbnbwwwwwwww",
    "bbbddbbbbbbbbbbbwwwwwwww",
    "bbbbbbbbbnbbbbbbcwwwwwwc",
    "bbnbbbbbbbbbnbbb.cccccc.",
    "bbbbbbnbbbbbbbbb........",
    "bbbbbbbbbbbbbbbb........",
];

pub(crate) const CRATE: &[&str] = &[
    "nnnnnnnnnnnn",
    "nyyyyyyyyyyn",
    "nybbbbbbbbyn",
    "nybnbbbbnbyn",
    "nybbnbbnbbyn",
    "nybbbnnbbbyn",
    "nybbbnnbbbyn",
    "nybbnbbnbbyn",
    "nybnbbbbnbyn",
    "nybbbbbbbbyn",
    "nyyyyyyyyyyn",
    "nnnnnnnnnnnn",
];

/// Letters of 3x5, five rows of three bits each from the top.
const LETTERS: &[(char, u16)] = &[
    ('0', 0b111_101_101_101_111),
    ('1', 0b010_110_010_010_111),
    ('2', 0b111_001_111_100_111),
    ('3', 0b111_001_111_001_111),
    ('4', 0b101_101_111_001_001),
    ('5', 0b111_100_111_001_111),
    ('6', 0b111_100_111_101_111),
    ('7', 0b111_001_010_010_010),
    ('8', 0b111_101_111_101_111),
    ('9', 0b111_101_111_001_111),
    ('A', 0b010_101_111_101_101),
    ('B', 0b110_101_110_101_110),
    ('C', 0b011_100_100_100_011),
    ('D', 0b110_101_101_101_110),
    ('E', 0b111_100_110_100_111),
    ('F', 0b111_100_110_100_100),
    ('G', 0b011_100_101_101_011),
    ('H', 0b101_101_111_101_101),
    ('I', 0b111_010_010_010_111),
    ('J', 0b001_001_001_101_010),
    ('K', 0b101_101_110_101_101),
    ('L', 0b100_100_100_100_111),
    ('M', 0b101_111_111_101_101),
    ('N', 0b110_101_101_101_101),
    ('O', 0b010_101_101_101_010),
    ('P', 0b110_101_110_100_100),
    ('Q', 0b010_101_101_111_011),
    ('R', 0b110_101_110_101_101),
    ('S', 0b011_100_010_001_110),
    ('T', 0b111_010_010_010_010),
    ('U', 0b101_101_101_101_111),
    ('V', 0b101_101_101_101_010),
    ('W', 0b101_101_111_111_101),
    ('X', 0b101_101_010_101_101),
    ('Y', 0b101_101_010_010_010),
    ('Z', 0b111_001_010_100_111),
    (' ', 0),
    ('.', 0b000_000_000_000_010),
    (':', 0b000_010_000_010_000),
    ('-', 0b000_000_111_000_000),
    ('!', 0b010_010_010_000_010),
    ('?', 0b111_001_010_000_010),
];

/// 16 columns of 4x6 cells. A letter that is not drawn above is a block.
pub(crate) fn letters() -> Image {
    let mut pixels = vec![0u32; 16 * 4 * 6 * 6];
    for (at, character) in (FIRST_CHARACTER..=LAST_CHARACTER).enumerate() {
        let known = LETTERS
            .iter()
            .find(|(name, _)| *name == character.to_ascii_uppercase());
        let bits = known.map_or(0x7FFF, |(_, bits)| *bits);
        for bit in 0..15 {
            if bits >> (14 - bit) & 1 == 1 {
                let (x, y) = (at % 16 * 4 + bit % 3, at / 16 * 6 + bit / 3);
                pixels[y * 64 + x] = u32::MAX;
            }
        }
    }
    Image {
        width: 64,
        height: 36,
        rgba: pixels.into_iter().flat_map(u32::to_be_bytes).collect(),
    }
}

const COLUMNS: u32 = 80;
const ROWS: u32 = 24;
/// The row of the grass; everything below it is earth.
const GROUND: u32 = 18;

fn level() -> Map {
    let cell = |column: u32, row: u32| match row {
        GROUND => 1,
        row if row > GROUND => 2,
        // A step in the ground, and clouds.
        row if row == GROUND - 1 && column % 27 > 22 => 1,
        4 if column % 11 == 3 => 3,
        8 if column % 13 == 7 => 3,
        _ => 0,
    };
    Map {
        image: "tiles".into(),
        tile: 8,
        columns: COLUMNS,
        rows: ROWS,
        cells: (0..COLUMNS * ROWS)
            .map(|at| cell(at % COLUMNS, at / COLUMNS))
            .collect(),
        units_per_pixel: 1.0,
    }
}

fn flat_content() -> Result<Items, AssetError> {
    let mut library = Library::new();
    library
        .image("hero", paint(HERO))
        .image("tiles", paint(TILES))
        .image("crate", paint(CRATE))
        .image("letters", letters())
        .sprite(
            "hero/walk",
            Sprite {
                image: "hero".into(),
                x: 0,
                y: 0,
                width: 8,
                height: 12,
                frames: 2,
                pivot_x: 4,
                pivot_y: 12,
                units_per_pixel: 1.0,
            },
        )
        .sprite(
            "crate",
            Sprite {
                image: "crate".into(),
                x: 0,
                y: 0,
                width: 12,
                height: 12,
                frames: 1,
                pivot_x: 6,
                pivot_y: 12,
                units_per_pixel: 1.0,
            },
        )
        .map("level", level())
        .font(
            "small",
            Font {
                image: "letters".into(),
                cell_width: 4,
                cell_height: 6,
                columns: 16,
            },
        );
    library.finish()
}

event!(
    /// The hero tells herself to take the next step.
    Step for hero { hero: Entity }
);

/// Walks one pixel to the right in each tick.
struct Hero {
    x: f32,
    y: f32,
    steps: u64,
}

impl Hero {
    fn step(&mut self, _: &Step, _: &mut Me) -> Outcome {
        self.x += 1.0;
        self.steps += 1;
        Ok(())
    }

    fn show(&self, me: &mut Me) -> Outcome {
        me.send(Step { hero: me.id() });
        me.send(Focus {
            x: self.x,
            y: self.y,
            z: 0.0,
        });
        me.send(DrawSprite {
            sprite: "hero/walk".into(),
            frame: self.steps / 8 % 2,
            x: self.x,
            y: self.y,
            z: 0.0,
            layer: 1,
            flip: false,
            tint: WHITE,
        });
        me.send(DrawText {
            font: "small".into(),
            text: format!("Marrow\nsteps: {}", self.steps),
            x: 8,
            y: 8,
            layer: 0,
            color: 0x1A1C_2CFF,
        });
        Ok(())
    }
}

struct Crate {
    x: f32,
    layer: i64,
}

/// How far the camera looks above the point it follows.
struct Camera {
    y: f32,
}

/// The top of the grass.
pub(crate) const FLOOR: f32 = ((ROWS - GROUND) * 8) as f32;

fn define(game: &mut LinkedGame) {
    game.entity("hero", |kind| {
        kind.uses(renderer::NAME)
            .at_start(Hero {
                x: 200.0,
                y: FLOOR,
                steps: 0,
            })
            .inspect_with(|hero| {
                BTreeMap::from([
                    ("x".into(), InspectValue::F32(hero.x)),
                    ("steps".into(), InspectValue::U64(hero.steps)),
                ])
            })
            .on(Hero::step)
            .every_tick(Hero::show);
    });
    game.entity("crate", |kind| {
        kind.uses(renderer::NAME)
            .at_start(Crate { x: 262.0, layer: 0 })
            .at_start(Crate { x: 322.0, layer: 2 })
            .every_tick(|own: &Crate, me| {
                me.send(DrawSprite {
                    sprite: "crate".into(),
                    frame: 0,
                    x: own.x,
                    y: FLOOR,
                    z: 0.0,
                    layer: own.layer,
                    flip: false,
                    tint: WHITE,
                });
                Ok(())
            });
    });
    scenery(game);
}

/// The level, and a camera that looks a little above the point it follows.
pub(crate) fn scenery(game: &mut LinkedGame) {
    game.entity("level", |kind| {
        kind.uses(renderer::NAME).at_start(()).every_tick(|(), me| {
            me.send(DrawMap {
                map: "level".into(),
                x: 0.0,
                y: (ROWS * 8) as f32,
                z: 0.0,
                layer: 0,
            });
            Ok(())
        });
    });
    game.entity("camera", |kind| {
        kind.uses(renderer::NAME)
            .at_start(Camera { y: 42.0 })
            .every_tick(|camera: &Camera, me| {
                me.send(View2d {
                    width: WIDTH,
                    height: HEIGHT,
                    x: 0.0,
                    y: camera.y,
                    background: SKY,
                });
                Ok(())
            });
    });
}

type Define = fn(&mut LinkedGame);

struct Game {
    name: &'static str,
    /// Its game.toml.
    manifest: &'static str,
    content: fn() -> Result<Items, AssetError>,
    define: Define,
    /// The size of its picture.
    size: (u64, u64),
}

/// The size of a window at first: three times the picture in it.
fn window((width, height): (u64, u64)) -> (u32, u32) {
    (width as u32 * 3, height as u32 * 3)
}

const GAMES: [Game; 3] = [
    Game {
        name: "flat",
        manifest: GAME,
        content: flat_content,
        define,
        size: (WIDTH, HEIGHT),
    },
    Game {
        name: "deep",
        manifest: GAME,
        content: deep::content,
        define: deep::define,
        size: (deep::WIDTH, deep::HEIGHT),
    },
    Game {
        name: "walk",
        manifest: PLAYED,
        content: flat_content,
        define: walk::define,
        size: (WIDTH, HEIGHT),
    },
];

/// The names of all games, as a usage text shows them.
pub fn names() -> String {
    GAMES.map(|game| game.name).join("|")
}

/// A game by its name. `code` is the error of the command that asks for it.
fn game(name: &str, code: &str) -> Result<&'static Game, EngineError> {
    GAMES.iter().find(|game| game.name == name).ok_or_else(|| {
        EngineError::usage(
            code,
            format!("There is no game {name:?}."),
            format!("Pass --game {}.", names()),
        )
    })
}

/// Links a game as a host would: both handles go to the renderer.
fn start(game: &Game, access: &GpuAccess) -> Result<Recorded, EngineError> {
    start_with(game, access, None)
}

fn start_with(
    game: &Game,
    access: &GpuAccess,
    fail_on_tick: Option<u64>,
) -> Result<Recorded, EngineError> {
    let items = (game.content)()
        .map_err(|error| EngineError::project(error.code, error.message, error.hint))?;
    let (content, _) = share(items);
    let manifest_text = match fail_on_tick {
        Some(_) => format!("{}[bricks.faulty]\nversion = \"1.0.0\"\n", game.manifest),
        None => game.manifest.to_string(),
    };
    let manifest = GameManifest::parse("game.toml", &manifest_text)?;
    let mut bricks = vec![renderer::brick(access, &content)?, input::brick()?];
    if let Some(tick) = fail_on_tick {
        bricks.push(
            faulty::brick_at(tick)
                .map_err(|error| EngineError::project(error.code, error.message, error.hint))?,
        );
    }
    let mut linked = link(&manifest, &bricks)?;
    (game.define)(&mut linked);
    Ok(Recorded::new(linked.initialize()?))
}

/// Sends the input of one tick through the controls, for the tick that opens next.
pub fn press(runtime: &mut Recorded, inputs: &[DeviceInput]) -> Result<(), EngineError> {
    let next = Tick(runtime.runtime().tick().0 + 1);
    for input in inputs {
        let (control, params) = match *input {
            DeviceInput::Pointer {
                x,
                y,
                width,
                height,
            } => (
                "cap:input/pointer",
                serde_json::json!({ "x": x, "y": y, "width": width, "height": height }),
            ),
            DeviceInput::Key {
                key,
                pressed,
                changed,
            } => (
                "cap:input/key",
                serde_json::json!({ "key": key, "pressed": pressed, "changed": changed }),
            ),
        };
        runtime.call(control, next, &params)?;
    }
    Ok(())
}

/// What the windows of one run showed: each size once, and its last tick.
#[derive(Default)]
struct Shown {
    access: Option<GpuAccess>,
    windows: BTreeMap<(u32, u32), u64>,
    /// Why the game could not start, with its own code.
    refused: Option<EngineError>,
    /// What `--record` wrote, or why it could not be written.
    recording: Option<serde_json::Value>,
    record_error: Option<EngineError>,
}

pub struct PlayOrder {
    pub game: String,
    pub files: Option<Files>,
    pub watch: bool,
    pub resize: Option<(u32, u32)>,
    pub record: Option<PathBuf>,
    pub fail_at: Option<u64>,
}

type Playing = (Recorded, Option<Watcher>);
type Start = Box<dyn FnOnce(&GpuAccess) -> Result<Playing, EngineError>>;

/// `testing-suite play`: a game in a window until somebody closes it. With
/// `resize`, the window takes that size after half a second and closes after one.
/// With `record`, the keys and clicks are written to the file when the window
/// closes or the game fails. With `fail_at`, the proof's failing brick is
/// linked in and stops the game at that tick. With `watch`, edits of the files
/// show in the window, and a rejected one is a JSON line on standard error.
/// Returns the last tick and every size that was shown, by width, as JSON.
pub fn play(order: PlayOrder, adapter: AdapterOverride) -> Result<String, EngineError> {
    use eng_platform::windowed::{PilotCommand, WindowedHooks, run_windowed_with_adapter};
    let PlayOrder {
        game: name,
        files,
        watch,
        resize,
        record,
        fail_at,
    } = order;
    // A game without the input brick has no use for keys.
    let (size, takes_keys, start): (_, _, Start) = match files {
        Some(files) => {
            let record = record.clone();
            let start: Start = Box::new(move |access| {
                let (game, watcher) = gallery::start(files, watch, access)?;
                Ok((game, watcher.map(|watcher| watcher.recording(record))))
            });
            ((gallery::WIDTH, gallery::HEIGHT), false, start)
        }
        None => {
            let game = game(&name, "play.invalid_args")?;
            (
                game.size,
                game.manifest.contains("[bricks.input]"),
                Box::new(move |access| Ok((start_with(game, access, fail_at)?, None))),
            )
        }
    };
    let shown = Rc::new(RefCell::new(Shown::default()));
    let compose = {
        let shown = Rc::clone(&shown);
        move |access: &GpuAccess| {
            shown.borrow_mut().access = Some(*access);
            start(access).map_err(|error| {
                let failed =
                    PlatformError::new("platform.run_failed", &*error.message, &*error.hint);
                shown.borrow_mut().refused = Some(error);
                failed
            })
        }
    };
    let turn = {
        let shown = Rc::clone(&shown);
        let record = record.clone();
        move |(runtime, watcher): &mut Playing, inputs: &[DeviceInput]| {
            if let Some(watcher) = watcher {
                watcher.follow(runtime, &mut std::io::stderr());
            }
            let outcome = (|| {
                if takes_keys {
                    press(runtime, inputs).map_err(game_failed)?;
                }
                runtime.step().map_err(game_failed)
            })();
            // The window drops the game after a failure, so the recording is
            // written here, inside the hook that failed.
            if outcome.is_err()
                && let Some(path) = record.as_ref()
                && let Err(error) = runtime.record(path)
            {
                shown.borrow_mut().record_error = Some(error);
            }
            outcome
        }
    };
    let draw = {
        let shown = Rc::clone(&shown);
        move |(runtime, _): &mut Playing| {
            let mut shown = shown.borrow_mut();
            let presented = |access: Option<GpuAccess>| access.map_or(0, |a| a.presented_frames());
            let before = presented(shown.access);
            runtime.draw().map_err(game_failed)?;
            let size = shown.access.and_then(|access| access.target_size());
            if let Some(size) = size.filter(|_| presented(shown.access) > before) {
                let tick = runtime.runtime().tick().0;
                shown.windows.insert(size, tick);
            }
            Ok(())
        }
    };
    let close = {
        let shown = Rc::clone(&shown);
        move |(runtime, _): &Playing| {
            if let Some(path) = record.as_ref() {
                match runtime.record(path) {
                    Ok(written) => shown.borrow_mut().recording = Some(written),
                    Err(error) => shown.borrow_mut().record_error = Some(error),
                }
            }
            let windows = shown.borrow().windows.clone();
            let windows = windows.iter().map(|((width, height), until)| {
                serde_json::json!({ "width": width, "height": height, "until_tick": until })
            });
            let windows: Vec<_> = windows.collect();
            let mut report =
                serde_json::json!({ "tick": runtime.runtime().tick().0, "windows": windows });
            if let Some(written) = shown.borrow().recording.clone() {
                report["recording"] = written;
            }
            report.to_string()
        }
    };
    let mut stage = 0;
    let pilot = move |frames: u64| {
        let command = match (stage, resize) {
            (0, Some((width, height))) if frames >= 30 => PilotCommand::Resize { width, height },
            (1, Some(_)) if frames >= 60 => PilotCommand::Close,
            _ => return vec![],
        };
        stage += 1;
        vec![command]
    };
    let (width, height) = window(size);
    let hooks = WindowedHooks::new(compose, turn, draw, close, pilot);
    let title = format!("Marrow: {name}");
    let run = run_windowed_with_adapter(&title, width, height, adapter, hooks);
    let report = run.map_err(|error| {
        let refused = shown.borrow_mut().refused.take();
        refused.unwrap_or_else(|| from_platform(error))
    })?;
    if let Some(error) = shown.borrow_mut().record_error.take() {
        return Err(error);
    }
    Ok(report)
}

/// Plays every game in a real window at two sizes. It proves that frames reach the
/// window at each size, not what is in them: a window cannot be read back. The
/// tests of render-retro check those pixels in an offscreen target. Each run is a
/// process of its own, because a process can open only one event loop.
pub fn a_game_plays_in_a_window() -> Verdict {
    if !windowed_proof_enabled() {
        return Ok(());
    }
    let suite = std::env::current_exe().map_err(text)?;
    if suite.file_stem().and_then(|name| name.to_str()) != Some("testing-suite") {
        return Err(format!("run the suite itself, not {}", suite.display()));
    }
    let blind = matches!(adapter_override_from_env(), Ok(AdapterOverride::None));
    for game in GAMES {
        let name = game.name;
        let run = std::process::Command::new(&suite)
            .args(["play", "--game", name, "--resize", "500x300"])
            .output()
            .map_err(text)?;
        let (out, problem) = (
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr),
        );
        if blind {
            let error: serde_json::Value = serde_json::from_str(&problem).map_err(text)?;
            if run.status.success() || error["code"] != "platform.no_adapter" {
                return Err(format!("{name} without an adapter: {out} {problem}"));
            }
            continue;
        }
        if !run.status.success() {
            return Err(format!("{name} did not play: {problem}"));
        }
        let report: serde_json::Value = serde_json::from_str(&out).map_err(text)?;
        let windows = report["windows"].as_array().ok_or("no windows")?;
        // The first picture exists at tick 1.
        let showed = |(width, height): (u32, u32)| {
            windows.iter().any(|window| {
                window["width"] == width
                    && window["height"] == height
                    && window["until_tick"].as_u64() >= Some(1)
            })
        };
        if !showed(window(game.size)) || !showed((500, 300)) {
            return Err(format!("{name} did not show both sizes: {out}"));
        }
        println!("{name} in a window: {}", out.trim());
    }
    Ok(())
}

/// `play --record` writes the recording when the window closes, and when the
/// game fails inside it; either recording replays. Spawns the real binary, so
/// it runs only inside the suite itself.
pub fn a_played_game_records_when_the_window_closes_or_the_game_fails() -> Verdict {
    if !windowed_proof_enabled() {
        return Ok(());
    }
    let suite = std::env::current_exe().map_err(text)?;
    if suite.file_stem().and_then(|name| name.to_str()) != Some("testing-suite") {
        return Err(format!("run the suite itself, not {}", suite.display()));
    }
    if matches!(adapter_override_from_env(), Ok(AdapterOverride::None)) {
        return Ok(());
    }

    // The window closes: the recording is written, ending in a state.
    let closed = std::env::temp_dir().join(format!(
        "marrow-windowed-closed-{}.jsonl",
        std::process::id()
    ));
    let run = std::process::Command::new(&suite)
        .args([
            "play",
            "--game",
            "walk",
            "--resize",
            "500x300",
            "--record",
            &closed.display().to_string(),
        ])
        .output()
        .map_err(text)?;
    if !run.status.success() {
        return Err(format!(
            "play --record did not close cleanly: {}",
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    let report: serde_json::Value = serde_json::from_slice(&run.stdout).map_err(text)?;
    if report["recording"]["path"] != closed.display().to_string() {
        return Err(format!("the report does not name the recording: {report}"));
    }
    let recorded = std::fs::read_to_string(&closed).map_err(text)?;
    let first = recorded.lines().next().ok_or("empty recording")?;
    if !first.contains("\"recording\":1") || !first.contains("\"start\"") {
        return Err(format!("the first line is not a recording header: {first}"));
    }
    let last = recorded.lines().last().ok_or("empty recording")?;
    let end: serde_json::Value = serde_json::from_str(last).map_err(text)?;
    if end.get("state").is_none() || end.get("failed").is_some() {
        return Err(format!(
            "a clean close ends in a state, not a failure: {last}"
        ));
    }

    // The game fails inside the window: the recording is still written,
    // ending in the failure.
    let failed = std::env::temp_dir().join(format!(
        "marrow-windowed-failed-{}.jsonl",
        std::process::id()
    ));
    let run = std::process::Command::new(&suite)
        .args([
            "play",
            "--game",
            "walk",
            "--record",
            &failed.display().to_string(),
            "--fail-at",
            "20",
        ])
        .output()
        .map_err(text)?;
    if run.status.success() {
        return Err("play --fail-at closed cleanly".into());
    }
    let error: serde_json::Value = serde_json::from_slice(&run.stderr).map_err(text)?;
    if error["code"] != "platform.run_failed" {
        return Err(format!("the failure is not the game's: {error}"));
    }
    let recorded = std::fs::read_to_string(&failed).map_err(text)?;
    let last = recorded.lines().last().ok_or("empty recording")?;
    if last != "{\"end\":20,\"failed\":\"runtime.system_failed\"}" {
        return Err(format!("the failure is not recorded: {last}"));
    }

    // The clean recording replays the same.
    let run = std::process::Command::new(&suite)
        .args([
            "replay",
            "--game",
            "walk",
            "--file",
            &closed.display().to_string(),
        ])
        .output()
        .map_err(text)?;
    if !run.status.success() {
        return Err(format!(
            "the windowed recording did not replay: {}",
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    let result: serde_json::Value = serde_json::from_slice(&run.stdout).map_err(text)?;
    if result["same_end"] != true {
        return Err(format!(
            "the windowed recording ended differently: {result}"
        ));
    }
    Ok(())
}

/// The window behind a capture. Its size does not matter.
const BEHIND: Mode = Mode::Offscreen {
    width: 1,
    height: 1,
};

pub(crate) fn behind(adapter: AdapterOverride) -> Result<Session, EngineError> {
    Session::create(&BEHIND, adapter).map_err(to_engine)
}

pub fn open(name: &str, adapter: AdapterOverride) -> Result<(Recorded, Session), EngineError> {
    open_with(name, adapter, None)
}

/// `open`, with the proof's failing brick linked in.
pub fn open_faulty(
    name: &str,
    adapter: AdapterOverride,
    fail_on_tick: u64,
) -> Result<(Recorded, Session), EngineError> {
    open_with(name, adapter, Some(fail_on_tick))
}

fn open_with(
    name: &str,
    adapter: AdapterOverride,
    fail_on_tick: Option<u64>,
) -> Result<(Recorded, Session), EngineError> {
    let game = game(name, "capture.invalid_args")?;
    let session = behind(adapter)?;
    let runtime = start_with(game, &session.access(), fail_on_tick)?;
    Ok((runtime, session))
}

pub fn from_platform(error: PlatformError) -> EngineError {
    EngineError::new(ErrorClass::Runtime, error.code, error.message, error.hint)
}

/// A game that stops inside the window loop ends the loop with its own story.
pub(crate) fn game_failed(error: EngineError) -> PlatformError {
    PlatformError::new("platform.run_failed", error.message, error.hint)
}

pub fn to_engine(error: GpuError) -> EngineError {
    EngineError::new(ErrorClass::Runtime, error.code, error.message, error.hint)
}

/// What a host hands to `eng-control` so that it can capture.
pub fn camera(session: Session) -> TakePicture {
    Box::new(move || {
        let Picture {
            width,
            height,
            rgba,
        } = session.picture().map_err(to_engine)?;
        Ok(capture::Picture {
            width,
            height,
            rgba,
        })
    })
}

/// `testing-suite capture`: the command of `eng`, with a game linked in.
pub fn capture_game(
    (mut runtime, session): (Recorded, Session),
    frames: &[u64],
    out: &Path,
) -> Result<serde_json::Value, EngineError> {
    capture::capture(&mut runtime, &mut camera(session), frames, out)
}

/// `testing-suite replay`: a recording played again, without a window. The
/// arguments are checked before a session is opened, so a wrong call fails
/// the same way on a host without a GPU.
pub fn replay_game(
    name: &str,
    adapter: AdapterOverride,
    file: &str,
    until: Option<u64>,
    frames: &[u64],
    out: Option<&str>,
) -> Result<serde_json::Value, EngineError> {
    replay_with_files(name, adapter, file, until, frames, out, None)
}

pub(crate) fn replay_with_files(
    name: &str,
    adapter: AdapterOverride,
    file: &str,
    until: Option<u64>,
    frames: &[u64],
    out: Option<&str>,
    files: Option<Files>,
) -> Result<serde_json::Value, EngineError> {
    let mut body = serde_json::json!({ "file": file });
    if let Some(until) = until {
        body["until"] = serde_json::json!(until);
    }
    if !frames.is_empty() {
        body["frames"] = serde_json::json!(frames);
    }
    if let Some(out) = out {
        body["out"] = serde_json::json!(out);
    }
    let order = Order::parse(&body)?;
    let (mut runtime, session) = if name == gallery::NAME {
        gallery::open_replay(Path::new(file), files, adapter)?
    } else {
        game(name, "replay.invalid_args")?;
        open(name, adapter)?
    };
    let mut take = camera(session);
    replay::replay(&mut runtime, Some(&mut take), &order, || false)
}

fn pixel(picture: &Picture, x: usize, y: usize) -> u32 {
    let at = (y * picture.width as usize + x) * 4;
    picture.rgba[at..at + 4]
        .iter()
        .fold(0, |color, part| color << 8 | u32::from(*part))
}

/// The hero stays with her feet at (160, 132), and the level passes behind her.
fn expect(tick: u64, picture: &Picture) -> Verdict {
    let sky = SKY as u32;
    let mut places = vec![
        ("the sky", 300, 100, sky),
        ("the grass under her", 160, 132, ink('g')),
        ("the earth", 160, 148, ink('b')),
        ("the last row of the earth", 160, 179, ink('b')),
        ("the M", 8, 8, ink('k')),
        ("the gap between the letters", 11, 8, sky),
    ];
    let hero = [
        ("her hair", 157, 121, ink('r')),
        ("her shirt", 157, 125, ink('u')),
    ];
    places.extend(match tick {
        1 => vec![
            hero[0],
            hero[1],
            ("the back crate", 216, 120, ink('n')),
            ("the front crate", 276, 120, ink('n')),
        ],
        59 => vec![
            hero[0],
            hero[1],
            ("the back crate", 169, 120, ink('n')),
            ("the front crate", 218, 120, ink('n')),
        ],
        63 => vec![
            hero[0],
            hero[1],
            ("the crate behind her", 154, 120, ink('n')),
        ],
        // The front crate reaches her, and then hides her.
        119 => vec![
            hero[0],
            hero[1],
            ("the crate before her", 158, 120, ink('n')),
        ],
        _ => vec![
            ("the crate over her hair", 157, 121, ink('y')),
            ("the crate over her shirt", 157, 125, ink('b')),
        ],
    });
    for (name, x, y, color) in places {
        let found = pixel(picture, x, y);
        if found != color {
            return Err(format!(
                "tick {tick}: {name} at ({x}, {y}) is {found:08x}, not {color:08x}"
            ));
        }
    }
    Ok(())
}

const TICKS: [u64; 5] = [1, 59, 63, 119, 123];

/// Plays a game and returns the picture of each tick in `TICKS`.
fn pictures(name: &str, lose_device: bool) -> Result<(Vec<Picture>, Recorded), String> {
    let (mut runtime, session) = open(name, AdapterOverride::Auto).map_err(text)?;
    let mut pictures = Vec::new();
    for tick in TICKS {
        let ahead = tick - runtime.runtime().tick().0;
        for _ in 0..ahead {
            runtime.step().map_err(text)?;
        }
        if lose_device && tick == TICKS[2] {
            session.destroy_device().map_err(text)?;
        }
        runtime.draw().map_err(text)?;
        pictures.push(session.picture().map_err(text)?);
    }
    Ok((pictures, runtime))
}

fn shows(name: &str, size: (u64, u64), expect: impl Fn(u64, &Picture) -> Verdict) -> Verdict {
    let (first, _) = pictures(name, false)?;
    for (tick, picture) in TICKS.into_iter().zip(&first) {
        let found = (u64::from(picture.width), u64::from(picture.height));
        if found != size {
            return Err(format!("tick {tick} has the size {found:?}"));
        }
        expect(tick, picture)?;
    }
    if pictures(name, false)?.0 != first {
        return Err("two runs showed different pictures".into());
    }
    Ok(())
}

fn drawing_changes_nothing(name: &str) -> Verdict {
    let (seen, drawn) = pictures(name, false)?;
    let (seen_again, lost) = pictures(name, true)?;
    if seen != seen_again {
        return Err("a lost device changed the pictures".into());
    }
    let dormant = Session::create(&Mode::Dormant, AdapterOverride::None).map_err(text)?;
    let game = game(name, "capture.invalid_args").map_err(text)?;
    let mut never = start(game, &dormant.access()).map_err(text)?;
    for _ in 0..TICKS[4] {
        never.step().map_err(text)?;
    }
    let expected = never.runtime().inspect().map_err(text)?;
    for (what, runtime) in [("drawing", drawn), ("a lost device", lost)] {
        if runtime.runtime().inspect().map_err(text)? != expected {
            return Err(format!("{what} changed the entities"));
        }
    }
    Ok(())
}

pub fn a_2d_game_shows_the_right_pixels() -> Verdict {
    shows("flat", (WIDTH, HEIGHT), expect)
}

pub fn drawing_a_2d_game_changes_nothing() -> Verdict {
    drawing_changes_nothing("flat")
}

/// How bright a part of the picture is, from 0 to 255.
fn brightness(picture: &Picture, across: Range<usize>, down: Range<usize>) -> u32 {
    let count = (across.len() * down.len() * 3) as u32;
    let parts = down.flat_map(|y| across.clone().map(move |x| (x, y)));
    let parts = parts.flat_map(|(x, y)| pixel(picture, x, y).to_be_bytes().into_iter().take(3));
    parts.map(u32::from).sum::<u32>() / count
}

/// The hero stays in the middle while the camera circles her.
fn expect_deep(tick: u64, picture: &Picture) -> Verdict {
    for (name, x, y, color) in [
        ("the dusk", 160, 5, deep::DUSK as u32),
        ("the M", 8, 8, ink('w')),
        ("the gap between the letters", 11, 8, deep::DUSK as u32),
        // At tick 119 a crate and the wall lie behind these.
        ("her hair", 155, 110, ink('r')),
        ("her shirt", 160, 133, ink('u')),
    ] {
        let found = pixel(picture, x, y);
        if found != color {
            return Err(format!(
                "tick {tick}: {name} at ({x}, {y}) is {found:08x}, not {color:08x}"
            ));
        }
    }
    if tick == 119 {
        // Two sides of the crate at the right, one of them turned to the light.
        let dark = brightness(picture, 188..206, 138..160);
        let light = brightness(picture, 222..245, 145..165);
        if light * 2 < dark * 3 {
            return Err(format!("the light side is {light}, the dark one {dark}"));
        }
        // Fog is closer to the dusk than the stones are, and thicker far away.
        // Both parts of the floor are wide enough to hold light and dark stones.
        let apart = |across: Range<usize>, down: Range<usize>| {
            let dusk = (deep::DUSK as u32).to_be_bytes();
            let count = (across.len() * down.len()) as u32;
            let places = down.flat_map(|y| across.clone().map(move |x| (x, y)));
            let parts = places.flat_map(|(x, y)| {
                let color = pixel(picture, x, y).to_be_bytes();
                color
                    .into_iter()
                    .zip(dusk)
                    .map(|(a, b)| u32::from(a.abs_diff(b)))
            });
            parts.sum::<u32>() / count
        };
        let (far, near) = (apart(290..320, 112..118), apart(60..260, 190..240));
        if far == 0 || far * 4 > near * 3 {
            return Err(format!(
                "far stones are {far} from the dusk, near ones {near}"
            ));
        }
    }
    Ok(())
}

pub fn a_3d_game_shows_light_fog_and_depth() -> Verdict {
    shows("deep", (deep::WIDTH, deep::HEIGHT), expect_deep)
}

pub fn drawing_a_3d_game_changes_nothing() -> Verdict {
    drawing_changes_nothing("deep")
}
