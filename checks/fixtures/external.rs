// A macro from another crate hides nothing either.
fn main() {}

#[cfg(feature = "invalid-external")]
pub mod invalid {
    pub struct Cell;
    fixture_foreign::sealed!(Cell); // reject marrow_handwritten_event
    fixture_foreign::memory!(); // reject marrow_hidden_memory
    fixture_foreign::clock!(); // reject marrow_simulation_wall_clock
}
