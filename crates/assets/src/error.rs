use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("I/O error on {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("invalid archive {path}: {message}")]
    Archive { path: PathBuf, message: String },
    #[error("{0} is not a client jar, resource pack or directory")]
    NotASource(PathBuf),
    #[error("network error: {0}")]
    Network(String),
    #[error("unknown Minecraft version {0}")]
    UnknownVersion(String),
    #[error("downloaded file does not match its SHA-1 ({0})")]
    Checksum(String),
    #[error("invalid data: {0}")]
    Invalid(String),
    #[error("cancelled")]
    Cancelled,
}

impl AssetError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io { path: path.into(), source }
    }
}
