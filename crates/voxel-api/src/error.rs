//! Errors an agent can act on: a stable code, what went wrong, which
//! argument it was about and how to fix it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_project::{ProjectError, ProjectErrorKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// An argument is malformed or out of range. Fix it and call again.
    InvalidArgument,
    NotFound,
    AlreadyExists,
    /// The call does not fit the current state (no project open, nothing
    /// to undo). Usually another call must come first.
    FailedPrecondition,
    /// The project is open read-only (another process is writing it).
    ReadOnly,
    /// Another agent holds it (a region or file claim, or a task). Work
    /// elsewhere, ask them with team_post, or wait for the claim to end.
    Conflict,
    /// A size or count limit; split the work into smaller calls.
    LimitExceeded,
    /// Files written by a newer engine.
    TooNew,
    /// Files on disk are damaged; `project_validate` lists them.
    Corrupt,
    Io,
    GpuUnavailable,
    Cancelled,
    Timeout,
    /// A bug in the engine. The log in .voxel/logs has details.
    Internal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    /// The argument at fault, as a path such as `ops[3].shape.radius`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// What to do instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
            hint: None,
        }
    }

    pub fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, message).with_field(field)
    }

    pub fn precondition(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::FailedPrecondition, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Prefix the field path, for errors from nested validation.
    pub fn in_field(mut self, parent: &str) -> Self {
        self.field = Some(match self.field {
            Some(f) if f.starts_with('[') => format!("{parent}{f}"),
            Some(f) => format!("{parent}.{f}"),
            None => parent.to_string(),
        });
        self
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = serde_json::to_value(self.code)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        write!(f, "{code}: {}", self.message)?;
        if let Some(field) = &self.field {
            write!(f, " (argument {field})")?;
        }
        if let Some(h) = &self.hint {
            write!(f, ". Hint: {h}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ApiError {}

impl From<ProjectError> for ApiError {
    fn from(e: ProjectError) -> Self {
        let code = match e.kind {
            ProjectErrorKind::Io => ErrorCode::Io,
            ProjectErrorKind::NotFound => ErrorCode::NotFound,
            ProjectErrorKind::AlreadyExists => ErrorCode::AlreadyExists,
            ProjectErrorKind::InvalidName | ProjectErrorKind::OutsideProject => ErrorCode::InvalidArgument,
            ProjectErrorKind::Corrupt => ErrorCode::Corrupt,
            ProjectErrorKind::TooNew => ErrorCode::TooNew,
            ProjectErrorKind::Locked => ErrorCode::ReadOnly,
        };
        ApiError::new(code, e.message)
    }
}
