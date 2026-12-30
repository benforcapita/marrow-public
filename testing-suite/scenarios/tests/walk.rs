//! `walk`, played by keys and the mouse from the host's report to the pixels.

use eng_brick::{ControlArgs, ControlValue, LinkedRuntime};
use eng_core::{InspectValue, Tick};
use eng_gpu::{AdapterOverride, Picture, Session};
use eng_platform::input::{
    InputCapture, PointerButton, RawInput, RawKey, RawKeyCode, RawPointer, key_names,
};
use testing_suite::retro;

type Failure = Box<dyn std::error::Error>;

/// The game with a keyboard and a mouse, in a window of 960x540.
struct Played {
    game: LinkedRuntime,
    session: Session,
    devices: InputCapture,
}

fn key(code: RawKeyCode, pressed: bool) -> RawInput {
    RawInput::Key(RawKey { code, pressed })
}

fn moved((x, y): (f32, f32)) -> RawInput {
    RawInput::Pointer(RawPointer::Moved { x, y })
}

fn button(pressed: bool) -> RawInput {
    let button = PointerButton::Left;
    RawInput::Pointer(RawPointer::Button { button, pressed })
}

impl Played {
    fn new() -> Result<Self, Failure> {
        let (game, session) =
            retro::open("walk", AdapterOverride::Auto).map_err(|error| error.message)?;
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
        retro::press(&mut self.game, &self.devices.tick()).map_err(|error| error.message)?;
        self.game.step().map_err(|error| format!("{error:?}"))?;
        Ok(())
    }

    fn ticks(&mut self, count: u64) -> Result<(), Failure> {
        (0..count).try_for_each(|_| self.tick(&[]))
    }

    fn picture(&mut self) -> Result<Picture, Failure> {
        self.game.draw().map_err(|error| format!("{error:?}"))?;
        Ok(self.session.picture()?)
    }

    fn inspect(&self, kind: &str, name: &str) -> Result<Option<InspectValue>, Failure> {
        let entities = self.game.inspect().map_err(|error| format!("{error:?}"))?;
        let entity = entities.iter().find(|entity| entity.kind == kind);
        Ok(entity.and_then(|entity| entity.values.get(name).cloned()))
    }

    fn value(&self, kind: &str, name: &str) -> Result<f32, Failure> {
        match self.inspect(kind, name)? {
            Some(InspectValue::F32(value)) => Ok(value),
            other => Err(format!("{kind}.{name} is {other:?}").into()),
        }
    }

    fn hero(&self) -> Result<f32, Failure> {
        self.value("hero", "x")
    }
}

#[test]
fn a_key_moves_the_hero_and_the_picture_of_that_tick_shows_it() -> Result<(), Failure> {
    let mut played = Played::new()?;
    played.ticks(4)?;
    let start = played.hero()?;
    played.tick(&[key(RawKeyCode::KeyD, true)])?;
    assert_eq!(played.hero()?, start, "tick 5 only tells the brick");
    let before = played.picture()?;
    played.tick(&[key(RawKeyCode::KeyD, false)])?;
    assert_eq!(played.hero()?, start + 1.0);
    let moved = played.picture()?;
    assert_ne!(before, moved);
    // She stands still from here on, so a picture that lagged would still change.
    played.ticks(1)?;
    assert_eq!(played.hero()?, start + 1.0);
    assert_eq!(played.picture()?, moved);
    Ok(())
}

#[test]
fn holding_walks_and_releasing_stops() -> Result<(), Failure> {
    for (code, step) in [(RawKeyCode::KeyD, 1.0), (RawKeyCode::KeyA, -1.0)] {
        let mut played = Played::new()?;
        played.ticks(4)?;
        let start = played.hero()?;
        played.tick(&[key(code, true)])?;
        played.ticks(9)?;
        played.tick(&[key(code, false)])?;
        played.ticks(5)?;
        assert_eq!(played.hero()?, start + 10.0 * step, "{code:?}");
    }
    Ok(())
}

#[test]
fn a_jump_needs_a_new_press() -> Result<(), Failure> {
    let mut played = Played::new()?;
    played.ticks(4)?;
    let floor = played.value("hero", "y")?;
    let mut jumps = 0;
    let mut on_floor = true;
    for tick in 0..200 {
        // Down for 100 ticks, up for one, then down again.
        let happened = match tick {
            0 | 101 => vec![key(RawKeyCode::Space, true)],
            100 => vec![key(RawKeyCode::Space, false)],
            _ => vec![],
        };
        played.tick(&happened)?;
        let now = played.value("hero", "y")? <= floor;
        jumps += u32::from(on_floor && !now);
        on_floor = now;
        assert_eq!(
            jumps,
            1 + u32::from(tick > 101) - u32::from(tick < 1),
            "{tick}"
        );
    }
    assert!(on_floor);
    Ok(())
}

#[test]
fn a_key_can_change_its_meaning_while_it_is_down() -> Result<(), Failure> {
    let mut played = Played::new()?;
    played.ticks(4)?;
    let start = played.hero()?;
    played.tick(&[key(RawKeyCode::KeyD, true)])?;
    played.ticks(5)?;
    assert_eq!(played.hero()?, start + 5.0);
    played.tick(&[key(RawKeyCode::KeyR, true)])?;
    played.ticks(2)?;
    let stopped = played.hero()?;
    played.ticks(5)?;
    assert_eq!(played.hero()?, stopped, "KeyD means nothing any more");
    played.tick(&[key(RawKeyCode::KeyF, true)])?;
    played.ticks(3)?;
    assert_eq!(played.hero()?, stopped + 3.0);
    Ok(())
}

#[test]
fn losing_the_focus_stops_the_hero() -> Result<(), Failure> {
    let mut played = Played::new()?;
    played.ticks(4)?;
    let start = played.hero()?;
    played.tick(&[key(RawKeyCode::KeyD, true)])?;
    played.ticks(3)?;
    assert_eq!(played.hero()?, start + 3.0);
    played.devices.release_all();
    played.ticks(1)?;
    let stopped = played.hero()?;
    played.ticks(5)?;
    assert_eq!(played.hero()?, stopped);
    Ok(())
}

#[test]
fn a_click_finds_its_place_in_the_picture() -> Result<(), Failure> {
    for (window, click, place) in [
        // Enlarged three times, with bars of 20 and 80.
        ((1000, 700), (500.0, 350.0), (160, 90)),
        ((1000, 700), (20.0, 80.0), (0, 0)),
        ((960, 540), (302.0, 89.0), (100, 29)),
        ((320, 180), (100.0, 29.0), (100, 29)),
        // Too small for the picture, so it shows the middle.
        ((100, 100), (0.0, 0.0), (110, 40)),
    ] {
        let mut played = Played::new()?;
        played.devices.resized(window.0, window.1);
        played.ticks(4)?;
        let before = played.picture()?;
        played.tick(&[moved(click), button(true)])?;
        played.ticks(1)?;
        let after = played.picture()?;
        let changed: Vec<_> = before
            .rgba
            .chunks_exact(4)
            .zip(after.rgba.chunks_exact(4))
            .enumerate()
            .filter(|(_, (before, after))| before != after)
            .map(|(at, _)| (at as u32 % after.width, at as u32 / after.width))
            .collect();
        let corner = (
            changed.iter().map(|at| at.0).min(),
            changed.iter().map(|at| at.1).min(),
        );
        assert_eq!(
            corner,
            (Some(place.0), Some(place.1)),
            "{window:?} {click:?}"
        );
    }
    Ok(())
}

#[test]
fn a_click_counts_where_it_happened_while_the_mouse_moves_on() -> Result<(), Failure> {
    let (here, there) = ((60.0, 60.0), (300.0, 60.0));
    let click = [moved(here), button(true)];
    let on = moved(there);
    // The mouse moves on in the next tick, or still in the tick of the click.
    for ticks in [
        vec![click.to_vec(), vec![on]],
        vec![[&click[..], &[on]].concat()],
    ] {
        let mut played = Played::new()?;
        played.ticks(4)?;
        for happened in &ticks {
            played.tick(happened)?;
        }
        played.ticks(3)?;
        assert_eq!(played.inspect("mark", "x")?, Some(InspectValue::I64(20)));
        assert_eq!(played.inspect("mark", "y")?, Some(InspectValue::I64(20)));
    }
    Ok(())
}

#[test]
fn a_click_beside_the_picture_leaves_the_mark_where_it_is() -> Result<(), Failure> {
    let mut played = Played::new()?;
    played.devices.resized(1000, 700);
    played.ticks(4)?;
    // The picture lies between (20, 80) and (980, 620).
    for (click, place) in [
        ((500.0, 350.0), (160, 90)),
        ((19.0, 350.0), (160, 90)),
        ((500.0, 79.0), (160, 90)),
        ((980.0, 350.0), (160, 90)),
        ((500.0, 620.0), (160, 90)),
        ((979.0, 619.0), (319, 179)),
    ] {
        played.tick(&[moved(click), button(true)])?;
        played.tick(&[button(false)])?;
        let mark = (played.inspect("mark", "x")?, played.inspect("mark", "y")?);
        let place = (InspectValue::I64(place.0), InspectValue::I64(place.1));
        assert_eq!(mark, (Some(place.0), Some(place.1)), "{click:?}");
    }
    Ok(())
}

fn pointer(x: f32, y: f32, width: u64, height: u64) -> ControlArgs {
    ControlArgs::from([
        ("x".into(), ControlValue::F32(x)),
        ("y".into(), ControlValue::F32(y)),
        ("width".into(), ControlValue::U64(width)),
        ("height".into(), ControlValue::U64(height)),
    ])
}

#[test]
fn an_agent_moves_the_pointer_one_tick_before_it_acts() -> Result<(), Failure> {
    let mut played = Played::new()?;
    let act = ControlArgs::from([
        ("action".into(), ControlValue::String("mark".into())),
        ("pressed".into(), ControlValue::Bool(true)),
        ("changed".into(), ControlValue::Bool(true)),
    ]);
    let place = pointer(60.0, 60.0, 960, 540);
    played.game.enqueue("cap:input/pointer", Tick(5), &place)?;
    played
        .game
        .enqueue("cap:input/press-action", Tick(6), &act)?;
    played.ticks(6)?;
    assert_eq!(played.inspect("mark", "x")?, Some(InspectValue::I64(20)));
    Ok(())
}

#[test]
fn no_window_and_no_place_is_too_large() -> Result<(), Failure> {
    let mut played = Played::new()?;
    for (tick, x, side) in [
        (2, f32::MAX, u64::MAX),
        (3, f32::MIN, u64::MAX),
        (4, f32::MIN, 0),
        (5, f32::MAX, 0),
    ] {
        let place = pointer(x, x, side, side);
        played
            .game
            .enqueue("cap:input/pointer", Tick(tick), &place)?;
    }
    played.ticks(8)
}

#[test]
fn the_brick_knows_every_key_of_the_platform() {
    let mut names: Vec<_> = key_names().collect();
    names.sort_unstable();
    assert_eq!(names, input::KEYS);
}
