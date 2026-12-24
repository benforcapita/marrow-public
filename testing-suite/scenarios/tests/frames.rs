//! What the fight shows is as pinned as what it does: the same ticks, the same
//! frames. `fight.txt` is the golden output of `watch()`; regenerate it with
//! `cargo run -p testing-suite` when the game itself changes on purpose.

#[test]
fn the_fight_draws_the_same_frames() -> Result<(), String> {
    let pictures = testing_suite::watch()?;
    let golden = include_str!("fight.txt");
    assert_eq!(format!("{}\n", pictures.join("\n")), golden);
    Ok(())
}
