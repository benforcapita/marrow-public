//! Errors are data: a stable code, a message and a hint that says what to
//! change, in the `platform.*` namespace of LLD 06.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuError {
    pub code: &'static str,
    pub message: String,
    pub hint: String,
}

impl GpuError {
    pub fn new(code: &'static str, message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
        }
    }
}

impl fmt::Display for GpuError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: {} Hint: {}", self.code, self.message, self.hint)
    }
}

impl std::error::Error for GpuError {}
