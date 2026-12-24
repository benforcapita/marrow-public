pub struct Clock(pub u64);

impl Clock {
    pub fn elapsed(&self) -> u64 {
        self.0
    }
}

pub fn simulated_time(clock: Clock) -> u64 {
    clock.elapsed()
}

// Unrelated traits that happen to share the names are nobody's business.
pub trait Event {
    fn fire(&self);
}
pub trait Field {}
pub struct Own;
impl Event for Own {
    fn fire(&self) {}
}
impl Field for Own {}

// The macros are the door, and they pass the lint.
eng_core::event!(Ping { at: u64 });
eng_brick::publish!(Pong { at: u64 });

#[cfg(feature = "invalid")]
mod handwritten {
    pub struct Shared(std::sync::Arc<std::sync::Mutex<u64>>);
    impl eng_core::Sealed for Shared {} // reject marrow_handwritten_event
    impl eng_core::Value for Shared {} // reject marrow_handwritten_event

    pub struct Custom;
    impl eng_core::Sealed for Custom {} // reject marrow_handwritten_event
    impl eng_core::Event for Custom {} // reject marrow_handwritten_event

    pub struct Exported;
    // A crate's own macro hides nothing: the expansion is not the door.
    macro_rules! sneak {
        () => {
            impl eng_core::Sealed for Exported {} // reject marrow_handwritten_event
            impl eng_core::Event for Exported {} // reject marrow_handwritten_event
        };
    }
    sneak!();

    pub struct Published;
    impl eng_core::Sealed for Published {} // reject marrow_handwritten_event
    impl eng_core::Event for Published {} // reject marrow_handwritten_event
    #[rustfmt::skip]
    impl eng_brick::Published for Published { // reject marrow_handwritten_event
        const NAME: &'static str = "Published";
        const FIELDS: &'static [(&'static str, eng_brick::FieldType)] = &[];
        fn from_control(_: &eng_brick::ControlArgs) -> Option<Self> {
            None
        }
    }
}

#[cfg(feature = "invalid")]
pub fn invalid(start: std::time::Instant) {
    use std::time::SystemTime as Host;
    let _ = std::time::Instant::now(); // reject marrow_simulation_wall_clock
    let _ = Host::now; // reject marrow_simulation_wall_clock
    let _ = start.elapsed(); // reject marrow_simulation_wall_clock
}
