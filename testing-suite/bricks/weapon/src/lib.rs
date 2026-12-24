//! Announces shots, and the passing of time for whatever is in flight. It never
//! sees a bullet: a bullet is an entity that moves itself.

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Tick, Writer};
use testing_environment::{Environment, Event as Label, What};

pub const NAME: &str = "weapon";

publish!(Fired {});

publish!(
    /// Everything in flight moves one place.
    Fly {}
);

/// The shots of the test game: a tick and a number of bullets each.
const SHOTS: &[(u64, u64)] = &[
    (2, 2),
    (3, 1),
    (4, 1),
    (7, 2),
    (8, 1),
    (9, 1),
    (12, 2),
    (13, 1),
    (14, 1),
    (30, 1),
];

/// The brick with its own `brick.toml`, as a real brick ships.
pub fn brick(environment: &Environment) -> Result<NativeBrick, ManifestError> {
    let environment = *environment;
    let make = move |brick: &mut eng_core::Brick, _: &eng_brick::Settings| {
        brick.simulate("fly", |mut out: Writer<Fly>| {
            out.send(Fly {});
            Ok(())
        });
        // The first bullet of a shot, then the rest. Both send `Fired`, so they
        // need an order.
        for (name, first) in [("fire", true), ("burst", false)] {
            let log = environment;
            let mut fire = brick.simulate(name, move |tick: Tick, mut out: Writer<Fired>| {
                for &(_, bullets) in SHOTS.iter().filter(|shot| shot.0 == tick.0) {
                    let bullets = if first { 1 } else { bullets - 1 };
                    for _ in 0..bullets {
                        log.note(tick, NAME, What::Sent(Label::Order), None);
                        out.send(Fired {});
                    }
                }
                Ok(())
            });
            if !first {
                fire.after("fire");
            }
        }
        Ok(())
    };
    Ok(
        NativeBrick::new("weapon/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Fired>()
            .exports::<Fly>(),
    )
}
