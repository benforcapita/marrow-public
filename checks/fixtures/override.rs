// The project lints are forbidden, so no source attribute can lower them.
fn main() {}

#[cfg(feature = "invalid-override")]
pub mod invalid {
    #[allow(marrow_hidden_memory)] // reject E0453
    pub mod memory {}
    #[allow(marrow_simulation_wall_clock)] // reject E0453
    pub mod clock {}
    #[expect(marrow_handwritten_event)] // reject E0453
    pub mod events {}
}
