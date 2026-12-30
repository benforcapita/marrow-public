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

// A typed error is the contract, and private code may still pass text around.
pub struct Failure {
    pub code: &'static str,
}
pub fn typed(name: &str) -> Result<u64, Failure> {
    text(name).map_err(|message| Failure {
        code: if message.is_empty() { "x.empty" } else { "x.y" },
    })
}
fn text(name: &str) -> Result<u64, String> {
    Err(name.into())
}
pub fn names_the_failure() {
    let result = typed("a");
    assert!(matches!(&result, Err(error) if error.code == "x.y"));
    assert!(typed("a").is_err_and(|error| error.code == "x.y"));
    let _ = typed("a").is_err();
    assert!(!matches!(typed("a"), Ok(1)));
    let fine: Result<u64, Failure> = Ok(1);
    assert!(!fine.is_err());
    assert!(fine.is_ok());
    // Every failure stops these two.
    assert!(match typed("a") {
        Err(_) => false,
        Ok(value) => value == 1,
    });
    assert!(match typed("a") {
        Ok(value) => value == 1,
        Err(_) => false,
    });
    // The other arm names the failure, wherever it stands.
    assert!(match typed("a") {
        Ok(_) => false,
        Err(error) => error.code == "x.y",
    });
    // Nothing failed here.
    #[rustfmt::skip]
    assert!(match Some(2) { Some(value) => value == 2, _ => true });
}
// Its variants only share their names with those of a `Result`.
pub enum Door {
    Ok(u64),
    Err(u64),
}
pub fn a_door_is_no_result(door: &Door) {
    assert!(matches!(door, Door::Err(_)));
    assert!(!matches!(door, Door::Ok(_)));
}
// These errors carry nothing that a message could repeat.
pub fn nothing_to_keep(lock: &std::sync::Mutex<u64>) -> Result<u64, Failure> {
    let value = lock.lock().map_err(|_poison| Failure { code: "x.y" })?;
    let boxed: Box<dyn std::any::Any> = Box::new(*value);
    let number = boxed.downcast::<u64>();
    number.map(|n| *n).map_err(|_other| Failure { code: "x.y" })
}
// An odd name for a cause that is kept all the same.
pub fn kept(text: &str) -> Result<u8, Box<dyn std::error::Error>> {
    text.parse::<u8>()
        .map_err(|_cause| format!("not a number: {_cause}").into())
}
// A private field is nobody's API, even in a public struct.
pub struct Hooks {
    draw: Box<dyn Fn() -> Result<(), String>>,
}
impl Hooks {
    pub fn draw(&self) -> bool {
        (self.draw)().is_ok()
    }
}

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
pub trait Untyped {
    fn text(&self) -> Result<u64, String>; // reject marrow_untyped_error
    fn borrowed(&self) -> Result<u64, &'static str>; // reject marrow_untyped_error
    // A hook is part of the API too: its text would replace the caller's code.
    fn hook(&self, draw: &dyn Fn() -> Result<(), String>); // reject marrow_untyped_error
}

#[cfg(feature = "invalid")]
pub struct OpenHooks {
    pub draw: Box<dyn Fn() -> Result<(), String>>, // reject marrow_untyped_error
}

#[cfg(feature = "invalid")]
pub fn vague() {
    assert!(typed("a").is_err()); // reject marrow_vague_failure
    let result = typed("b");
    assert!(result.is_err(), "accepted b"); // reject marrow_vague_failure
    assert!(typed("c").err().is_some()); // reject marrow_vague_failure
    assert!(matches!(typed("d"), Err(_))); // reject marrow_vague_failure
    #[rustfmt::skip]
    assert!(match typed("e") { Err(_) => true, Ok(value) => value == 1 }); // reject marrow_vague_failure
    #[rustfmt::skip]
    assert!(match typed("f") { Err(_) => { true } Ok(value) => value == 1 }); // reject marrow_vague_failure
    #[rustfmt::skip]
    assert!(match typed("g") { Ok(_) => false, Err(_) => true }); // reject marrow_vague_failure
    #[rustfmt::skip]
    assert!(match typed("h") { Ok(1) => true, Ok(_) => false, Err(_) => true }); // reject marrow_vague_failure
    #[rustfmt::skip]
    assert!(match typed("i") { Ok(_) => false, _ => true }); // reject marrow_vague_failure
    assert!(!typed("j").is_ok()); // reject marrow_vague_failure
    assert!(!matches!(typed("k"), Ok(_))); // reject marrow_vague_failure
    assert!(typed("l").ok().is_none()); // reject marrow_vague_failure
    assert!(!typed("m").ok().is_some()); // reject marrow_vague_failure
    assert!(!typed("n").err().is_none()); // reject marrow_vague_failure
    #[rustfmt::skip]
    assert!(!match typed("o") { Err(_) => false, Ok(_) => true }); // reject marrow_vague_failure
}

#[cfg(feature = "invalid")]
pub fn lost(text: &str) -> Result<u8, Failure> {
    let fail = || Failure { code: "x.y" };
    let _ = text.parse::<u8>().map_err(|_unparsed| fail()); // reject marrow_lost_cause
    text.parse::<u8>().map_err(|_| fail()) // reject marrow_lost_cause
}

#[cfg(feature = "invalid")]
pub fn invalid(start: std::time::Instant) {
    use std::time::SystemTime as Host;
    let _ = std::time::Instant::now(); // reject marrow_simulation_wall_clock
    let _ = Host::now; // reject marrow_simulation_wall_clock
    let _ = start.elapsed(); // reject marrow_simulation_wall_clock
}
