//! Announces that a target is due. It creates nothing: the game tells the runtime
//! which entity to create for it.

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Tick, Writer};
use testing_environment::{Environment, Event as Label, What};

pub const NAME: &str = "spawner";

publish!(
    /// A target is due; the game decides which entity to create for it.
    Due { place: u64, health: i64 }
);

/// The targets of the test game: a tick, a place and health each.
const TARGETS: &[(u64, u64, i64)] = &[(1, 10, 2), (1, 15, 2), (1, 20, 2)];

/// The brick with its own `brick.toml`, as a real brick ships.
pub fn brick(environment: &Environment) -> Result<NativeBrick, ManifestError> {
    let log = *environment;
    let make = move |brick: &mut eng_core::Brick, _: &eng_brick::Settings| {
        brick.prepare("call", move |tick: Tick, mut out: Writer<Due>| {
            for &(_, place, health) in TARGETS.iter().filter(|target| target.0 == tick.0) {
                log.note(tick, NAME, What::Sent(Label::Order), None);
                out.send(Due { place, health });
            }
            Ok(())
        });
        Ok(())
    };
    Ok(
        NativeBrick::new("spawner/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Due>(),
    )
}
