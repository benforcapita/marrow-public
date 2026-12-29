//! The host platform: window lifecycle, fixed-tick pacing and raw input
//! capture. It owns the GPU session's custody and never issues a drawing
//! call; renderer bricks draw through the access the runner hands them.

pub mod error;
pub mod input;
pub mod lifecycle;
pub mod pacing;
pub mod windowed;

pub use error::PlatformError;
