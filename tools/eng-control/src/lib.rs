//! Host-side control API for Marrow: project scaffolding/validation, schema
//! export, unified `EngineError`, and command dispatch shared by CLI, JSON-RPC,
//! and MCP adapters.

pub mod dispatch;
pub mod error;
pub mod project;
pub mod schema;

pub use dispatch::{Request, dispatch_offline};
pub use error::{EngineError, ErrorClass};
pub use schema::{CommandSpec, ControlInfo, command_input_schema, command_specs};
