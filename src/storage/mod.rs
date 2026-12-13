mod attachments;
mod config;
mod notes;
#[cfg(test)]
mod tests;

pub use attachments::*;
pub use config::*;
pub use notes::*;

use crate::domain::NoteId;
use std::{
    fmt, fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    ConfigParse(String),
    InvalidName(String),
    AlreadyExists(NoteId),
    ExternalConflict { id: NoteId },
    InvalidBaseDir(String),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::ConfigParse(reason) => write!(f, "Invalid configuration: {reason}"),
            Self::InvalidName(name) => write!(f, "Invalid note name: {name:?}"),
            Self::AlreadyExists(id) => write!(f, "A note named {id} already exists"),
            Self::ExternalConflict { id } => write!(f, "{id} changed on disk"),
            Self::InvalidBaseDir(reason) => write!(f, "Invalid notes folder: {reason}"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub type StorageResult<T> = Result<T, StorageError>;

fn atomic_write(
    path: &Path,
    content: &str,
    permissions: Option<fs::Permissions>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_file_name(format!(".marklight.{}.{n}.tmp", std::process::id()));
        match fs::File::create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = (|| {
        if let Some(mode) = permissions {
            file.set_permissions(mode)?;
        }
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn existing_metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
