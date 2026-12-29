//! GPU knowledge outside the kernel: session creation, the access handle
//! renderer bricks capture, bookkeeping calls and readback. Drawing calls
//! never live here; renderer bricks issue them.

mod access;
mod error;
mod session;

pub use access::{Frame, GpuAccess};
pub use error::GpuError;
pub use session::{AdapterOverride, Mode, Session};
