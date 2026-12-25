//! Announces that a target is due. It creates nothing: the game tells the runtime
//! which entity to create for it. Which targets exist is a setting: the brick
//! asks `Cast` every tick and the game's director answers `Casted`.

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Reader, Tick, Writer};
use testing_environment::{Environment, Event as Label, What};

pub const NAME: &str = "spawner";

publish!(
    /// Asks the game's director which targets are due this tick.
    Cast {}
);

publish!(
    /// The director's answer to `Cast`: one target due this tick.
    Casted { place: u64, health: i64 }
);

publish!(
    /// A target is due; the game decides which entity to create for it.
    Due { place: u64, health: i64 }
);

/// The brick with its own `brick.toml`, as a real brick ships.
pub fn brick(environment: &Environment) -> Result<NativeBrick, ManifestError> {
    let log = *environment;
    let make = move |brick: &mut eng_core::Brick| {
        brick.prepare("call", |mut out: Writer<Cast>| {
            out.send(Cast {});
            Ok(())
        });
        brick.simulate(
            "raise",
            move |tick: Tick, answers: Reader<Casted>, mut out: Writer<Due>| {
                for answer in answers.read() {
                    log.note(tick, NAME, What::Sent(Label::Order), None);
                    out.send(Due {
                        place: answer.place,
                        health: answer.health,
                    });
                }
                Ok(())
            },
        );
        Ok(())
    };
    Ok(
        NativeBrick::new("spawner/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Cast>()
            .exports::<Casted>()
            .exports::<Due>()
            .writes::<Due>("spawn"),
    )
}
