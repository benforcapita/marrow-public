//! Draws a line of text from what entities show it. It never looks at them.

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Reader, Tick, Writer};
use testing_environment::{Environment, Picture};

pub const NAME: &str = "screen";
const WIDTH: usize = 36;

publish!(
    /// Asks everything visible to show itself.
    Refresh {}
);

publish!(
    /// An entity's answer to `Refresh`.
    Show { place: u64, shape: String }
);

publish!(
    /// Adds a mark beside the next picture.
    Mark {}
);

/// The brick with its own `brick.toml`, as a real brick ships.
pub fn brick(environment: &Environment) -> Result<NativeBrick, ManifestError> {
    let environment = *environment;
    let make = move |brick: &mut eng_core::Brick, _: &eng_brick::Settings| {
        brick.prepare("ask", |mut out: Writer<Refresh>| {
            out.send(Refresh {});
            Ok(())
        });
        brick.draw(
            "line",
            move |tick: Tick, shown: Reader<Show>, marks: Reader<Mark>| {
                // A drawing shows the latest tick, so every show here is current.
                let mut line = ['.'; WIDTH];
                for show in shown.read() {
                    let place = line.get_mut(show.place as usize);
                    if let (Some(place), Some(shape)) = (place, show.shape.chars().next()) {
                        *place = shape;
                    }
                }
                environment.show(Picture {
                    tick: tick.0,
                    line: line.iter().collect(),
                    marks: marks.read().len(),
                });
                Ok(())
            },
        );
        Ok(())
    };
    Ok(
        NativeBrick::new("screen/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Refresh>()
            .exports::<Show>()
            .exports::<Mark>(),
    )
}
