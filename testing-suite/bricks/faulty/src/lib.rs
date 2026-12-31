//! Fails on purpose, to see how the kernel stops.

use eng_brick::{ManifestError, NativeBrick};
use eng_core::{SystemError, Tick};

pub const CODE: &str = "faulty.on_purpose";
/// The tick it fails in.
pub const TICK: u64 = 5;

pub type Outcome = Result<(), SystemError>;

pub fn fail(now: Tick, at: u64) -> Outcome {
    if now.0 == at {
        return Err(SystemError::new(
            CODE,
            "Failed on purpose.",
            "Remove this brick.",
        ));
    }
    Ok(())
}

/// The brick with its manifest; `draw` picks whether "fail" sits in the draw slot.
fn brick_in(file: &str, source: &str, draw: bool) -> Result<NativeBrick, ManifestError> {
    let make = move |brick: &mut eng_core::Brick| {
        if draw {
            brick.draw("fail", move |now: Tick| fail(now, TICK));
        } else {
            brick.simulate("fail", move |now: Tick| fail(now, TICK));
        }
        Ok(())
    };
    NativeBrick::new(file, source, make)
}

/// Fails in a tick phase. The game picks the phase in game.toml.
pub fn brick() -> Result<NativeBrick, ManifestError> {
    brick_in("faulty/brick.toml", include_str!("../brick.toml"), false)
}

/// Fails in a tick phase at `tick` instead of `TICK`, for the record/replay
/// proof, whose recording must be long enough to hold real input.
pub fn brick_at(tick: u64) -> Result<NativeBrick, ManifestError> {
    let make = move |brick: &mut eng_core::Brick| {
        brick.simulate("fail", move |now: Tick| fail(now, tick));
        Ok(())
    };
    NativeBrick::new("faulty/brick.toml", include_str!("../brick.toml"), make)
}

/// Fails the first time the tick is drawn.
pub fn brick_drawing() -> Result<NativeBrick, ManifestError> {
    brick_in(
        "faulty/draw.brick.toml",
        include_str!("../draw.brick.toml"),
        true,
    )
}
