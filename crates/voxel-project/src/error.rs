use std::fmt;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectErrorKind {
    /// A file or folder could not be read or written.
    Io,
    NotFound,
    AlreadyExists,
    InvalidName,
    /// A file exists but does not parse, or contradicts another file.
    Corrupt,
    /// Written by a newer engine than this one.
    TooNew,
    /// Another process holds the project.
    Locked,
    /// A path that would leave the project folder.
    OutsideProject,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectError {
    pub kind: ProjectErrorKind,
    pub message: String,
}

impl ProjectError {
    pub fn new(kind: ProjectErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn io(path: &Path, e: std::io::Error) -> Self {
        let kind = match e.kind() {
            std::io::ErrorKind::NotFound => ProjectErrorKind::NotFound,
            std::io::ErrorKind::AlreadyExists => ProjectErrorKind::AlreadyExists,
            _ => ProjectErrorKind::Io,
        };
        Self::new(kind, format!("{}: {e}", path.display()))
    }

    pub fn corrupt(path: &Path, what: impl fmt::Display) -> Self {
        Self::new(ProjectErrorKind::Corrupt, format!("{}: {what}", path.display()))
    }
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProjectError {}
