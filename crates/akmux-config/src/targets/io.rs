use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::core::error::Result;
use crate::core::files;

pub trait TargetIo: Send + Sync
{
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>>;
    fn write_atomic(&self, path: &Path, contents: &[u8], private: bool) -> Result<()>;
    fn remove(&self, path: &Path) -> Result<()>;
    fn exists(&self, path: &Path) -> bool;
}

#[derive(Debug, Default, Clone)]
pub struct LocalTargetIo;

impl TargetIo for LocalTargetIo
{
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>>
    {
        files::read_optional(path)
    }

    fn write_atomic(&self, path: &Path, contents: &[u8], private: bool) -> Result<()>
    {
        files::write_atomic(path, contents, private)
    }

    fn remove(&self, path: &Path) -> Result<()>
    {
        files::remove_file_if_exists(path)
    }

    fn exists(&self, path: &Path) -> bool
    {
        path.exists()
    }
}

/// In-memory filesystem used by adapter and transaction tests.
#[derive(Debug, Default, Clone)]
pub struct MemoryTargetIo
{
    files: std::sync::Arc<Mutex<BTreeMap<PathBuf, Vec<u8>>>>,
    fail_writes: std::sync::Arc<Mutex<std::collections::BTreeSet<PathBuf>>>,
}

impl MemoryTargetIo
{
    pub fn new() -> Self
    {
        Self::default()
    }

    pub fn insert(&self, path: impl Into<PathBuf>, contents: impl Into<Vec<u8>>)
    {
        self.files.lock().expect("memory filesystem lock").insert(path.into(), contents.into());
    }

    pub fn snapshot(&self) -> BTreeMap<PathBuf, Vec<u8>>
    {
        self.files.lock().expect("memory filesystem lock").clone()
    }

    pub fn fail_next_write(&self, path: impl Into<PathBuf>)
    {
        self.fail_writes.lock().expect("memory filesystem lock").insert(path.into());
    }
}

impl TargetIo for MemoryTargetIo
{
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>>
    {
        Ok(self.files.lock().expect("memory filesystem lock").get(path).cloned())
    }

    fn write_atomic(&self, path: &Path, contents: &[u8], _private: bool) -> Result<()>
    {
        let should_fail = self.fail_writes.lock().expect("memory filesystem lock").remove(path);
        if should_fail {
            return Err(crate::core::error::Error::Other(format!("injected write failure at {}", path.display())));
        }
        self.files.lock().expect("memory filesystem lock").insert(path.to_path_buf(), contents.to_vec());
        Ok(())
    }

    fn remove(&self, path: &Path) -> Result<()>
    {
        self.files.lock().expect("memory filesystem lock").remove(path);
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool
    {
        self.files.lock().expect("memory filesystem lock").contains_key(path)
    }
}
