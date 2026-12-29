//! Errors are data: a stable code, a message and a hint that says what to
//! change, in the `platform.*` namespace of LLD 06.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformError {
    pub code: &'static str,
    pub message: String,
    pub hint: String,
}

impl PlatformError {
    pub fn new(code: &'static str, message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
        }
    }
}

impl From<eng_gpu::GpuError> for PlatformError {
    fn from(error: eng_gpu::GpuError) -> Self {
        Self {
            code: error.code,
            message: error.message,
            hint: error.hint,
        }
    }
}

impl fmt::Display for PlatformError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: {} Hint: {}", self.code, self.message, self.hint)
    }
}

impl std::error::Error for PlatformError {}
