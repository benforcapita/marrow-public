use std::sync::Mutex;

// A fixed table is a setting, not memory.
static SPEEDS: [u64; 2] = [1, 2];

fn main() {
    let _ = fixture_sim::Clock(SPEEDS[0]).elapsed();
    let _ = Mutex::new(0);
    #[cfg(feature = "invalid-brick")]
    let _ = std::time::SystemTime::now(); // reject marrow_simulation_wall_clock
}

#[cfg(feature = "invalid-brick")]
pub mod invalid {
    use std::cell::Cell;
    use std::sync::{LazyLock, Mutex, atomic::AtomicU64};

    pub static SCORE: AtomicU64 = AtomicU64::new(0); // reject marrow_hidden_memory
    pub static TARGETS: Mutex<Vec<u64>> = Mutex::new(Vec::new()); // reject marrow_hidden_memory
    pub static LATER: LazyLock<u64> = LazyLock::new(|| 1); // reject marrow_hidden_memory
    pub static mut TICKS: u64 = 0; // reject marrow_hidden_memory
    thread_local! { // reject marrow_hidden_memory
        pub static COUNT: Cell<u64> = const { Cell::new(0) }; // reject marrow_hidden_memory
    }
    pub fn inside() -> &'static AtomicU64 {
        static HIDDEN: AtomicU64 = AtomicU64::new(0); // reject marrow_hidden_memory
        &HIDDEN
    }
}
