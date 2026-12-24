// The workspace forbids these, so no source attribute can lower them.
fn main() {}

#[cfg(feature = "invalid-order-override")]
pub mod invalid {
    #[allow(clippy::disallowed_types)] // reject E0453
    pub mod order {}
    #[allow(clippy::all)] // reject E0453
    pub mod group {}
    #[allow(unsafe_code)] // reject E0453
    pub mod memory {}
}
