//! Host-side control API for Marrow: project scaffolding/validation, schema
//! export, unified `EngineError`, live session state machine, strict control
//! codec, and JSON-RPC 2.0 transport.

pub mod codec;
pub mod dispatch;
pub mod error;
pub mod jsonrpc;
pub mod mcp;
pub mod project;
pub mod schema;
pub mod session;

pub use dispatch::{Request, dispatch_offline};
pub use error::{EngineError, ErrorClass};
pub use schema::{CommandSpec, ControlInfo, command_input_schema, command_specs};
pub use session::{SessionHandle, SessionState};
