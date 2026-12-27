use std::fmt;

/// A scene or prefab failure with a stable code, a human-readable message,
/// the normalized project-relative file, the entity/field path, and a hint
/// saying what to change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneError {
    pub code: &'static str,
    pub message: String,
    pub file: Option<String>,
    pub path: Option<String>,
    pub hint: String,
}

impl SceneError {
    pub fn new(
        code: &'static str,
        message: impl Into<String>,
        file: Option<String>,
        path: Option<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            file,
            path,
            hint: hint.into(),
        }
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if let Some(file) = &self.file {
            write!(f, " in {file}")?;
        }
        if let Some(path) = &self.path {
            write!(f, " at {path}")?;
        }
        write!(f, " {}", self.hint)
    }
}

impl std::error::Error for SceneError {}
