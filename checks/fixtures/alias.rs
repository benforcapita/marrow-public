// Renaming the kernel crates renames nothing.
extern crate eng_brick as eb;
extern crate eng_core as ec;

fn main() {}

ec::event!(Ping { at: u64 });
eb::publish!(Pong { at: u64 });

#[cfg(feature = "invalid-alias")]
pub mod invalid {
    pub struct Cell;
    impl ec::Sealed for Cell {} // reject marrow_handwritten_event
    impl ec::Value for Cell {} // reject marrow_handwritten_event
    #[rustfmt::skip]
    impl eb::Field for Cell { // reject marrow_handwritten_event
        const TYPE: eb::FieldType = eb::FieldType::I64;
        fn from_control(_: &eb::ControlValue) -> Option<Self> {
            None
        }
    }

    pub struct Custom;
    impl ec::Sealed for Custom {} // reject marrow_handwritten_event
    impl ec::Event for Custom {} // reject marrow_handwritten_event
    #[rustfmt::skip]
    impl eb::Published for Custom { // reject marrow_handwritten_event
        const NAME: &'static str = "Custom";
        const FIELDS: &'static [(&'static str, eb::FieldType)] = &[];
        fn from_control(_: &eb::ControlArgs) -> Option<Self> {
            None
        }
    }
}
