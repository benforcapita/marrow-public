use std::sync::atomic::AtomicU64;

// Host code outside the simulation may keep state.
static FRAMES: AtomicU64 = AtomicU64::new(0);

fn main() {
    let _ = &FRAMES;
    let _ = std::time::Instant::now();
    let _ = fixture_sim::Clock(1).elapsed();
}
