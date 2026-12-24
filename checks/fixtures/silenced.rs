// Nor can an attribute inside another crate's macro.
fn main() {}

#[cfg(feature = "invalid-external-override")]
pub mod invalid {
    fixture_foreign::silenced!(); // reject E0453
}
