//! Announces shots, and the passing of time for whatever is in flight. It never
//! sees a bullet: a bullet is an entity that moves itself. Which shots exist is
//! a setting: the brick asks `Aim` every tick and the game's director answers
//! `Aimed`.

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Reader, Tick, Writer};
use testing_environment::{Environment, Event as Label, What};

pub const NAME: &str = "weapon";

publish!(
    /// Asks the game's director which shots fire this tick.
    Aim {}
);

publish!(
    /// The director's answer to `Aim`: one shot firing this tick.
    Aimed { bullets: u64 }
);

publish!(Fired {});

publish!(
    /// Everything in flight moves one place.
    Fly {}
);

/// The brick with its own `brick.toml`, as a real brick ships.
pub fn brick(environment: &Environment) -> Result<NativeBrick, ManifestError> {
    let environment = *environment;
    let make = move |brick: &mut eng_core::Brick| {
        brick.prepare("aim", |mut out: Writer<Aim>| {
            out.send(Aim {});
            Ok(())
        });
        brick.simulate("fly", |mut out: Writer<Fly>| {
            out.send(Fly {});
            Ok(())
        });
        // The first bullet of a shot, then the rest. Both send `Fired`, so they
        // need an order.
        for (name, first) in [("fire", true), ("burst", false)] {
            let log = environment;
            let mut fire = brick.simulate(
                name,
                move |tick: Tick, answers: Reader<Aimed>, mut out: Writer<Fired>| {
                    for answer in answers.read() {
                        let bullets = if first {
                            u64::from(answer.bullets > 0)
                        } else {
                            answer.bullets.saturating_sub(1)
                        };
                        for _ in 0..bullets {
                            log.note(tick, NAME, What::Sent(Label::Order), None);
                            out.send(Fired {});
                        }
                    }
                    Ok(())
                },
            );
            if !first {
                fire.after("fire");
            }
        }
        Ok(())
    };
    Ok(
        NativeBrick::new("weapon/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Aim>()
            .exports::<Aimed>()
            .exports::<Fired>()
            .exports::<Fly>(),
    )
}
