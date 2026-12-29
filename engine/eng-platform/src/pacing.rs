//! Fixed-tick pacing: 60 ticks per game second. The only place wall-clock
//! time enters the engine; callers pass elapsed time in, so tests inject
//! fake time and the windowed loop reads the clock exactly once per turn.

use std::time::Duration;

/// One tick: a sixtieth of a game second, rounded down to whole nanoseconds.
/// All accounting uses this constant, so the rounding never accumulates
/// inside the engine.
pub const TICK: Duration = Duration::from_nanos(1_000_000_000 / 60);

/// The most ticks one turn may run. A stall pays back at most this much per
/// turn and the rest is dropped, so catching up can never spiral the loop.
pub const MAX_CATCHUP: u32 = 8;

/// What one loop turn owes the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// How many fixed ticks are due this turn.
    pub ticks: u32,
    /// Whether a redraw should happen: state advanced, so there is something
    /// new to show.
    pub redraw: bool,
}

/// The accumulator. No clock lives inside; `turn` takes elapsed time as a
/// parameter.
pub struct Pacer {
    credit: Duration,
}

impl Default for Pacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Pacer {
    pub fn new() -> Self {
        Self {
            credit: Duration::ZERO,
        }
    }

    /// Pays `elapsed` into the accumulator and settles the turn. Catch-up is
    /// capped per turn; excess credit from a stall is dropped rather than
    /// carried, so a hang cannot starve the loop.
    pub fn turn(&mut self, elapsed: Duration) -> Turn {
        self.credit += elapsed;
        let mut ticks = 0;
        while self.credit >= TICK && ticks < MAX_CATCHUP {
            self.credit -= TICK;
            ticks += 1;
        }
        if ticks == MAX_CATCHUP {
            self.credit = Duration::ZERO;
        }
        Turn {
            ticks,
            redraw: ticks > 0,
        }
    }

    /// Time remaining until the next fixed tick is due. Used by the windowed
    /// event loop so `ControlFlow::WaitUntil` wakes on the exact tick boundary
    /// instead of sleeping a full tick past partial credit.
    pub fn until_next(&self) -> Duration {
        TICK.saturating_sub(self.credit)
    }
}
