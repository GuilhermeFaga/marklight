use super::{StorageError, StorageResult, atomic_write, existing_metadata};
use crate::domain::AppConfig;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| expand_tilde(Path::new("~/.config")))
        .join("marklight")
}

pub fn default_config_path() -> PathBuf {
    config_dir().join("config.toml")
}
pub fn default_themes_dir() -> PathBuf {
    config_dir().join("themes")
}

pub fn expand_tilde(path: &Path) -> PathBuf {
    if let Ok(rest) = path.strip_prefix("~")
        && let Some(home) = env::var_os("HOME")
    {
        let mut result = PathBuf::from(home);
        if !rest.as_os_str().is_empty() {
            result.push(rest);
        }
        return result;
    }
    path.to_owned()
}

pub fn load_config(path: &Path) -> StorageResult<AppConfig> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| StorageError::ConfigParse(e.to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(AppConfig::default()),
        Err(e) => Err(e.into()),
    }
}

pub fn save_config(path: &Path, config: &AppConfig) -> StorageResult<()> {
    let text =
        toml::to_string_pretty(config).map_err(|e| StorageError::ConfigParse(e.to_string()))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let permissions = existing_metadata(path)?.map(|m| m.permissions());
    Ok(atomic_write(path, &text, permissions)?)
}

pub fn ensure_base_dir(dir: &Path) -> StorageResult<()> {
    if let Err(e) = fs::create_dir_all(dir)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e.into());
    }
    validate_base_dir(dir)
}

pub fn validate_base_dir(dir: &Path) -> StorageResult<()> {
    fs::read_dir(dir)
        .map(|_| ())
        .map_err(|e| StorageError::InvalidBaseDir(format!("{}: {e}", dir.display())))
}
