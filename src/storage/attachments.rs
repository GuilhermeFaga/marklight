use super::{StorageError, StorageResult, expand_tilde};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const ATTACHMENTS_DIR: &str = "attachments";

pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "gif", "webp"]
                .iter()
                .any(|e| ext.eq_ignore_ascii_case(e))
        })
}

pub fn format_markdown_destination(path: &str) -> String {
    let path = path.replace('\\', "/");
    if path.contains(char::is_whitespace) || path.contains(['(', ')', '<', '>']) {
        format!("<{}>", path.replace('<', "\\<").replace('>', "\\>"))
    } else {
        path
    }
}

fn store(
    base: &Path,
    name: &str,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> StorageResult<String> {
    let dir = base.join(ATTACHMENTS_DIR);
    fs::create_dir_all(&dir)?;
    if !dir.canonicalize()?.starts_with(base.canonicalize()?) {
        return Err(StorageError::InvalidBaseDir(
            "Attachments directory outside workspace".into(),
        ));
    }
    let (stem, ext) = name.rfind('.').map_or((name, ""), |i| name.split_at(i));
    let mut filename = name.to_owned();
    let mut n = 2_u64;
    loop {
        let path = dir.join(&filename);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(err) = write(&mut file).and_then(|_| file.sync_all()) {
                    let _ = fs::remove_file(path);
                    return Err(err.into());
                }
                return Ok(format!("{ATTACHMENTS_DIR}/{filename}"));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                filename = format!("{stem}-{n}{ext}");
                n += 1;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

pub fn save_pasted_image(base_dir: &Path, png_bytes: &[u8]) -> StorageResult<String> {
    if !png_bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid PNG image data").into());
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    store(base_dir, &format!("pasted-image-{ts}.png"), |file| {
        file.write_all(png_bytes)
    })
}

pub fn import_attachment_file(base_dir: &Path, source: &Path) -> StorageResult<(String, bool)> {
    if !source.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Attachment must be a regular file",
        )
        .into());
    }
    let image = is_image_path(source);
    fs::create_dir_all(base_dir)?;
    let canonical = source.canonicalize()?;
    if let Ok(rel) = canonical.strip_prefix(base_dir.canonicalize()?) {
        return Ok((rel.to_string_lossy().replace('\\', "/"), image));
    }
    let mut name = source
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    name.retain(|c| !c.is_control() && !matches!(c, '/' | '\\'));
    let name = name.trim_start_matches('.');
    let mut input = File::open(canonical)?;
    let rel = store(
        base_dir,
        if name.is_empty() { "attachment" } else { name },
        |file| io::copy(&mut input, file).map(|_| ()),
    )?;
    Ok((rel, image))
}

fn decode_path(raw: &str) -> Option<String> {
    let mut bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    while let Some((&first, rest)) = bytes.split_first() {
        if let [b'%', a, b, tail @ ..] = bytes
            && let (Some(hi), Some(lo)) = ((*a as char).to_digit(16), (*b as char).to_digit(16))
        {
            decoded.push((hi * 16 + lo) as u8);
            bytes = tail;
        } else {
            decoded.push(first);
            bytes = rest;
        }
    }
    String::from_utf8(decoded).ok()
}

pub fn resolve_media_path(base_dir: &Path, raw_src: &str) -> Option<PathBuf> {
    let raw = raw_src.trim();
    let raw = raw
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(raw)
        .trim()
        .split(['?', '#'])
        .next()?;
    let lower = raw.to_ascii_lowercase();
    if raw.is_empty()
        || ["http://", "https://", "data:", "mailto:"]
            .iter()
            .any(|s| lower.starts_with(s))
    {
        return None;
    }
    let file_url = lower.starts_with("file://");
    let decoded = decode_path(if file_url { &raw[7..] } else { raw })?;
    let path = Path::new(&decoded);
    let candidate = if path.is_absolute() && (file_url || Path::new(raw).is_absolute()) {
        path.to_owned()
    } else if file_url {
        return None;
    } else if raw.starts_with("~/") {
        expand_tilde(path)
    } else {
        let candidate = base_dir.join(path).canonicalize().ok()?;
        if !candidate.starts_with(base_dir.canonicalize().ok()?) {
            return None;
        }
        candidate
    };
    candidate.is_file().then_some(candidate)
}
