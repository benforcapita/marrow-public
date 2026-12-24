//! Macros from another crate, which the lints and lint levels must see through.

#[macro_export]
macro_rules! sealed {
    ($name:ident) => {
        impl eng_core::Sealed for $name {}
        impl eng_core::Value for $name {}
    };
}

#[macro_export]
macro_rules! memory {
    () => {
        pub static FOREIGN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    };
}

#[macro_export]
macro_rules! clock {
    () => {
        pub fn foreign_now() -> std::time::Instant {
            std::time::Instant::now()
        }
    };
}

#[macro_export]
macro_rules! silenced {
    () => {
        #[allow(marrow_hidden_memory)]
        pub static SILENCED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    };
}
