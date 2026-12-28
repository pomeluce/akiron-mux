use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;

use crate::core::model::ToolId;

pub const BACKUP_SCHEMA_VERSION: u32 = 1;
pub const BACKUP_KEY_REFERENCE: &str = "credential://akmux/backup-key";
pub const DEFAULT_RETENTION: usize = 20;

#[derive(Clone)]
pub struct BackupFileInput
{
    pub logical_name: String,
    pub original_native_path: String,
    pub contents: Vec<u8>,
    pub contains_secret: bool,
    pub classification: Option<String>,
}

impl fmt::Debug for BackupFileInput
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter
            .debug_struct("BackupFileInput")
            .field("logical_name", &self.logical_name)
            .field("original_native_path", &self.original_native_path)
            .field("contents_len", &self.contents.len())
            .field("contains_secret", &self.contains_secret)
            .field("classification", &self.classification)
            .finish()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupFile
{
    pub logical_name: String,
    pub original_path: String,
    pub file_name: String,
    pub sha256: String,
    pub size: u64,
    pub encrypted: bool,
    #[serde(default)]
    pub classification: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupRecord
{
    pub schema_version: u32,
    pub id: String,
    pub target_id: String,
    pub tool: ToolId,
    pub created_at: String,
    pub reason: String,
    pub files: Vec<BackupFile>,
    #[serde(default)]
    pub contains_secrets: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(flatten, default)]
    pub extra: Map<String, Value>,
}

impl BackupRecord
{
    pub fn file(&self, logical_name: &str) -> Option<&BackupFile>
    {
        self.files.iter().find(|file| file.logical_name == logical_name)
    }
}
