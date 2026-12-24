//! Tells entities that they touched. It knows only what they answer when it asks,
//! compares the answers of one tick and remembers nothing.

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Entity, Reader, Tick, Writer};
use testing_environment::{Environment, Event as Label, What};

pub const NAME: &str = "collision";

publish!(
    /// Asks everything that can collide where it is.
    Locate {}
);

publish!(
    /// An entity's answer to `Locate`.
    Body { entity: Entity, place: u64, bullet: bool }
);

publish!(
    /// Reaches the entity that was hit. What that costs is up to the entity.
    Hit for entity { entity: Entity }
);

/// The brick with its own `brick.toml`, as a real brick ships.
pub fn brick(environment: &Environment) -> Result<NativeBrick, ManifestError> {
    let log = *environment;
    let make = move |brick: &mut eng_core::Brick, _: &eng_brick::Settings| {
        brick.prepare("ask", |mut out: Writer<Locate>| {
            out.send(Locate {});
            Ok(())
        });
        brick.simulate(
            "compare",
            move |tick: Tick, bodies: Reader<Body>, mut out: Writer<Hit>| {
                let on = |bullet| {
                    bodies
                        .read()
                        .iter()
                        .filter(move |body| body.bullet == bullet)
                };
                for bullet in on(true) {
                    if let Some(target) = on(false).find(|other| other.place == bullet.place) {
                        for entity in [bullet.entity, target.entity] {
                            log.note(tick, NAME, What::Sent(Label::Hit), Some(entity));
                            out.send(Hit { entity });
                        }
                    }
                }
                Ok(())
            },
        );
        Ok(())
    };
    Ok(
        NativeBrick::new("collision/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Locate>()
            .exports::<Body>()
            .exports::<Hit>(),
    )
}
