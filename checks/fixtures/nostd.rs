// Without the std prelude, a renamed std is the only name diagnostics could print.
#![no_std]
extern crate std as s;

fn main() {}

#[cfg(feature = "invalid-nostd")]
pub mod invalid {
    pub fn now() -> s::time::Instant {
        s::time::Instant::now() // reject marrow_simulation_wall_clock
    }
    pub fn host() -> s::time::SystemTime {
        s::time::SystemTime::now() // reject marrow_simulation_wall_clock
    }
    s::thread_local! { // reject marrow_hidden_memory
        pub static COUNT: s::cell::Cell<u64> = const { s::cell::Cell::new(0) }; // reject marrow_hidden_memory
    }
}
