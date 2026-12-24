use std::sync::atomic::AtomicU64;

// Host code outside the simulation may keep state.
static FRAMES: AtomicU64 = AtomicU64::new(0);

fn main() {
    let _ = &FRAMES;
    let _ = std::time::Instant::now();
    let _ = fixture_sim::Clock(1).elapsed();
}

// Hosts may keep state and read the clock, but their events obey the same rule.
#[cfg(feature = "invalid-host")]
pub mod invalid {
    pub struct Shared;
    impl eng_core::Sealed for Shared {} // reject marrow_handwritten_event
    impl eng_core::Value for Shared {} // reject marrow_handwritten_event
}
