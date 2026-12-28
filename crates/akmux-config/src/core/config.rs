use std::path::{Path, PathBuf};

use crate::core::error::{Error, Result};
use crate::core::files;
use crate::core::model::AppConfig;

#[derive(Clone, Debug)]
pub struct ConfigStore
{
    root: PathBuf,
    persist_config_file: bool,
}

impl ConfigStore
{
    pub fn new(root: impl Into<PathBuf>) -> Self
    {
        Self {
            root: root.into(),
            persist_config_file: true,
        }
    }

    /// Creates a store whose backups/logs live under `root`, while `AppConfig` persistence
    /// is owned externally (e.g. `akmuxd.db` SQLite) so `config.json` is never read or written.
    pub fn new_without_config_file(root: impl Into<PathBuf>) -> Self
    {
        Self {
            root: root.into(),
            persist_config_file: false,
        }
    }

    pub fn open_default() -> Result<Self>
    {
        let base = dirs::config_dir().ok_or_else(|| Error::Other("the operating system did not provide a config directory".to_owned()))?;
        Ok(Self::new(base.join("akmux")))
    }

    pub fn root(&self) -> &Path
    {
        &self.root
    }

    pub fn config_path(&self) -> PathBuf
    {
        self.root.join("config.json")
    }

    pub fn backups_dir(&self) -> PathBuf
    {
        self.root.join("backups")
    }

    pub fn diagnostics_dir(&self) -> PathBuf
    {
        self.root.join("diagnostics")
    }

    pub fn logs_dir(&self) -> PathBuf
    {
        self.root.join("logs")
    }

    pub fn load(&self) -> Result<AppConfig>
    {
        if !self.persist_config_file {
            return Ok(AppConfig::default());
        }
        let path = self.config_path();
        let bytes = match files::read_optional(&path)? {
            Some(bytes) => bytes,
            None => return Ok(AppConfig::default()),
        };
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Err(Error::parse(&path, "config.json is empty"));
        }
        let config: AppConfig = serde_json::from_slice(&bytes).map_err(|error| Error::parse(&path, error.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    pub fn save(&self, config: &AppConfig) -> Result<()>
    {
        config.validate()?;
        if !self.persist_config_file {
            return Ok(());
        }
        files::ensure_dir(&self.root, true)?;
        let mut bytes = serde_json::to_vec_pretty(config).map_err(|error| Error::Other(format!("could not serialize config: {error}")))?;
        bytes.push(b'\n');
        files::write_atomic_internal(&self.config_path(), &bytes, true)
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trip_preserves_unknown_fields()
    {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        let raw = json!({
            "schema_version": 1,
            "targets": [{
                "id": "native:local",
                "kind": "native",
                "display_name": "Test",
                "home": "/home/test",
                "future_target_field": {"a": 1},
                "tools": {
                    "codex": {
                        "profiles": [],
                        "active_profile_id": null,
                        "future_tool_field": true
                    },
                    "future_tool": {"kept": true}
                }
            }],
            "ui": {"language": "zh-CN", "future_ui": 3},
            "future_top_level": "kept"
        });
        std::fs::write(store.config_path(), serde_json::to_vec_pretty(&raw).unwrap()).unwrap();
        let config = store.load().unwrap();
        assert_eq!(config.extra["future_top_level"], "kept");
        assert_eq!(config.targets[0].extra["future_target_field"]["a"], 1);
        assert_eq!(config.targets[0].tools.codex.extra["future_tool_field"], true);
        assert_eq!(config.ui.extra["future_ui"], 3);
        store.save(&config).unwrap();
        let written: serde_json::Value = serde_json::from_slice(&std::fs::read(store.config_path()).unwrap()).unwrap();
        assert_eq!(written["future_top_level"], "kept");
        assert_eq!(written["targets"][0]["future_target_field"]["a"], 1);
    }

    #[test]
    fn rejects_newer_schema()
    {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        std::fs::write(store.config_path(), br#"{"schema_version": 99}"#).unwrap();
        let error = store.load().unwrap_err();
        assert!(matches!(error, Error::ConfigVersion { found: 99, .. }));
    }

    #[test]
    fn missing_config_is_default()
    {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("missing"));
        assert!(store.load().unwrap().targets.is_empty());
    }
}
