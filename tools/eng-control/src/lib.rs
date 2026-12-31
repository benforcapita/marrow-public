//! Host-side control API for Marrow: project scaffolding/validation, schema
//! export, unified `EngineError`, live session state machine, strict control
//! codec, and JSON-RPC 2.0 transport.

pub mod capture;
pub mod codec;
pub mod dispatch;
pub mod error;
pub mod graph;
pub mod graph_render;
pub mod jsonrpc;
pub mod mcp;
pub mod png;
pub mod project;
pub mod recording;
pub mod replay;
pub mod schema;
pub mod session;
pub mod sha256;

pub use dispatch::{Request, dispatch_offline};
pub use error::{EngineError, ErrorClass};
pub use project::{check_project, check_project_with_registry};
pub use schema::{
    CommandSpec, ControlInfo, command_input_schema, command_specs, project_schema_with_registry,
};
pub use session::{SessionHandle, SessionState};
