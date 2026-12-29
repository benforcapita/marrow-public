//! An events-only brick: no systems, only vocabulary a harness injects.

use eng_core::FrameCount;
use testing_keys::Key;

const GAME: &str = "\n[bricks.keys]\nversion = \"1.0.0\"\n";

fn text<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

#[test]
fn an_events_only_brick_links_and_accepts_injected_input() -> Result<(), String> {
    let bricks = vec![testing_keys::brick().map_err(text)?];
    let manifest = eng_brick::GameManifest::parse("game.toml", GAME).map_err(text)?;
    let linked = eng_brick::link(&manifest, &bricks).map_err(text)?;
    let mut runtime = linked.initialize().map_err(text)?;
    runtime
        .run_with_input(FrameCount(2), |_, input| {
            input.send(Key {
                code: 1,
                pressed: true,
            });
        })
        .map_err(text)?;
    Ok(())
}
