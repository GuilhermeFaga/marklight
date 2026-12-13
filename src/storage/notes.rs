use super::{StorageError, StorageResult, atomic_write, existing_metadata};
use crate::domain::{DiskStamp, NoteEntry, NoteId};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

pub fn normalize_note_path(base_dir: &Path, id: &str) -> PathBuf {
    let base = base_dir.canonicalize().unwrap_or_else(|_| {
        let absolute = std::path::absolute(base_dir).unwrap_or_else(|_| base_dir.to_owned());
        let mut clean = PathBuf::new();
        for part in absolute.components() {
            match part {
                Component::CurDir => (),
                Component::ParentDir => {
                    clean.pop();
                }
                _ => clean.push(part),
            }
        }
        clean
    });
    base.join(id)
}

fn markdown(name: &str) -> bool {
    name.len() > 3 && name.as_bytes()[name.len() - 3..].eq_ignore_ascii_case(b".md")
}

fn note_path(base: &Path, id: &str) -> StorageResult<PathBuf> {
    if !markdown(id) || id.starts_with('.') || Path::new(id).file_name() != Some(id.as_ref()) {
        return Err(StorageError::InvalidName(id.into()));
    }
    Ok(base.join(id))
}

pub fn scan_notes(base_dir: &Path, archived: &BTreeSet<PathBuf>) -> StorageResult<Vec<NoteEntry>> {
    let mut notes = Vec::new();
    let base = normalize_note_path(base_dir, "");
    for entry in fs::read_dir(base_dir)? {
        let entry = entry?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if id.starts_with('.') || !markdown(&id) || !entry.file_type()?.is_file() {
            continue;
        }
        notes.push(NoteEntry {
            archived: archived.contains(&base.join(&id)),
            id,
            modified: entry.metadata()?.modified()?,
        });
    }
    notes.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.id.to_lowercase().cmp(&b.id.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(notes)
}

pub fn validate_note_name(raw: &str) -> StorageResult<NoteId> {
    let name = raw.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\'])
        || name.contains("..")
        || raw.chars().any(char::is_control)
    {
        return Err(StorageError::InvalidName(raw.into()));
    }
    Ok(if markdown(name) {
        name.into()
    } else {
        format!("{name}.md")
    })
}

fn stamp(meta: &fs::Metadata) -> io::Result<DiskStamp> {
    Ok(DiskStamp {
        modified: meta.modified()?,
        len: meta.len(),
    })
}

pub fn create_untitled_note(base_dir: &Path) -> StorageResult<(NoteId, DiskStamp)> {
    let mut n = 1u64;
    loop {
        let id = if n == 1 {
            "Untitled.md".to_owned()
        } else {
            format!("Untitled {n}.md")
        };
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(base_dir.join(&id))
        {
            Ok(file) => return Ok((id, stamp(&file.metadata()?)?)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e.into()),
        }
    }
}

pub fn load_note(base_dir: &Path, id: &str) -> StorageResult<(String, DiskStamp)> {
    let path = note_path(base_dir, id)?;
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(StorageError::InvalidName(id.into()));
    }
    let mut file = fs::File::open(path)?;
    let disk = stamp(&file.metadata()?)?;
    let mut content = String::new();
    file.read_to_string(&mut content)?;
    Ok((content, disk))
}

/// Fingerprint `id` without reading it, for tabs whose buffer stays on disk until selected.
pub fn stat_note(base_dir: &Path, id: &str) -> StorageResult<DiskStamp> {
    let path = note_path(base_dir, id)?;
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() {
        return Err(StorageError::InvalidName(id.into()));
    }
    Ok(stamp(&meta)?)
}

pub fn save_note(
    base_dir: &Path,
    id: &str,
    content: &str,
    expected: Option<DiskStamp>,
) -> StorageResult<DiskStamp> {
    let path = note_path(base_dir, id)?;
    let current = existing_metadata(&path)?;
    if let Some(meta) = &current {
        if !meta.is_file() {
            return Err(StorageError::InvalidName(id.into()));
        }
        if let Some(expected) = expected
            && stamp(meta)? != expected
        {
            return Err(StorageError::ExternalConflict { id: id.into() });
        }
    }
    atomic_write(&path, content, current.map(|m| m.permissions()))?;
    Ok(stamp(&fs::metadata(path)?)?)
}

pub fn rename_note(
    base_dir: &Path,
    old_id: &str,
    new_raw: &str,
) -> StorageResult<(NoteId, PathBuf, PathBuf)> {
    let new_id = validate_note_name(new_raw)?;
    let source = note_path(base_dir, old_id)?;
    let old = normalize_note_path(base_dir, old_id);
    let new = old.with_file_name(&new_id);
    if new_id != old_id {
        if existing_metadata(&new)?.is_some() {
            return Err(StorageError::AlreadyExists(new_id));
        }
        if !fs::symlink_metadata(&source)?.is_file() {
            return Err(StorageError::InvalidName(old_id.into()));
        }
        fs::rename(source, &new)?;
    }
    Ok((new_id, old, new))
}
