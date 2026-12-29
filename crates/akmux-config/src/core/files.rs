use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::core::error::{Error, Result};

const DEFAULT_MAX_READ: u64 = 16 * 1024 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn read_optional(path: &Path) -> Result<Option<Vec<u8>>>
{
    read_optional_limited(path, DEFAULT_MAX_READ)
}

pub fn read_optional_limited(path: &Path, max_bytes: u64) -> Result<Option<Vec<u8>>>
{
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::io(path, error)),
    };
    let metadata = file.metadata().map_err(|error| Error::io(path, error))?;
    if !metadata.is_file() {
        return Err(Error::Other(format!("{} is not a regular file", path.display())));
    }
    if metadata.len() > max_bytes {
        return Err(Error::Other(format!("{} is larger than the supported limit of {} bytes", path.display(), max_bytes)));
    }
    let capacity = usize::try_from(metadata.len().min(max_bytes)).unwrap_or(64 * 1024);
    let mut buffer = Vec::with_capacity(capacity);
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut buffer).map_err(|error| Error::io(path, error))?;
    if buffer.len() as u64 > max_bytes {
        return Err(Error::Other(format!("{} is larger than the supported limit of {} bytes", path.display(), max_bytes)));
    }
    Ok(Some(buffer))
}

pub fn read_string_optional(path: &Path) -> Result<Option<String>>
{
    let Some(bytes) = read_optional(path)? else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| Error::parse(path, format!("file is not valid UTF-8: {error}")))
}

pub fn write_atomic(path: &Path, contents: &[u8], private: bool) -> Result<()>
{
    write_atomic_impl(path, contents, private, true)
}

/// Atomic write for internal Akmux files (config, backups, diagnostics) that
/// refuses to traverse symbolic links.
pub fn write_atomic_internal(path: &Path, contents: &[u8], private: bool) -> Result<()>
{
    write_atomic_impl(path, contents, private, false)
}

fn write_atomic_impl(path: &Path, contents: &[u8], private: bool, follow_symlinks: bool) -> Result<()>
{
    if !follow_symlinks && is_symlink(path) {
        return Err(Error::ExternallyManaged(path.to_path_buf()));
    }
    let (destination, followed_symlink) = if follow_symlinks {
        let dest = resolve_destination(path)?;
        let followed = dest != path;
        (dest, followed)
    } else {
        (path.to_path_buf(), false)
    };
    let parent = destination
        .parent()
        .ok_or_else(|| Error::Other(format!("{} has no parent directory", destination.display())))?;
    ensure_dir(parent, private && !followed_symlink)?;

    #[cfg(unix)]
    let preserved_mode: Option<u32> = if private {
        None
    } else {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(&destination).ok().map(|m| m.permissions().mode() & 0o666)
    };

    let file_name = destination.file_name().and_then(|name| name.to_str()).unwrap_or("file");
    let mut last_error = None;
    for _ in 0..16 {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_name = format!(
            ".{file_name}.{}.{}.{}.akmux.tmp",
            std::process::id(),
            counter,
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        );
        let temp_path = parent.join(temp_name);

        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if private { 0o600 } else { 0o666 });
        }
        let mut file = match options.open(&temp_path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
                continue;
            }
            Err(error) => return Err(Error::io(&temp_path, error)),
        };

        let write_result = (|| -> std::io::Result<()> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if private {
                    file.set_permissions(fs::Permissions::from_mode(0o600))?;
                } else if let Some(mode) = preserved_mode {
                    file.set_permissions(fs::Permissions::from_mode(mode))?;
                }
            }
            file.write_all(contents)?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(error) = write_result {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(Error::io(&temp_path, error));
        }
        drop(file);

        if let Err(error) = replace_file(&temp_path, &destination) {
            let _ = fs::remove_file(&temp_path);
            return Err(Error::io(&destination, error));
        }
        sync_parent(parent);
        return Ok(());
    }

    Err(Error::Other(format!(
        "could not create a unique temporary file next to {}: {}",
        destination.display(),
        last_error.map(|error| error.to_string()).unwrap_or_else(|| "unknown error".to_owned())
    )))
}

pub fn remove_file_if_exists(path: &Path) -> Result<()>
{
    match fs::remove_file(path) {
        Ok(()) => {
            if let Some(parent) = path.parent() {
                sync_parent(parent);
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Error::io(path, error)),
    }
}

pub fn ensure_dir(path: &Path, private: bool) -> Result<()>
{
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        if private {
            builder.mode(0o700);
        }
        builder.create(path).map_err(|error| Error::io(path, error))?;
        if private && !is_home_dir(path) {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|error| Error::io(path, error))?;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = private;
        fs::create_dir_all(path).map_err(|error| Error::io(path, error))?;
    }
    Ok(())
}

#[cfg(unix)]
fn is_home_dir(path: &Path) -> bool
{
    let Some(home) = dirs::home_dir() else {
        return false;
    };
    if home == path {
        return true;
    }
    match (fs::canonicalize(&home), fs::canonicalize(path)) {
        (Ok(h), Ok(p)) => h == p,
        _ => false,
    }
}

pub fn is_symlink(path: &Path) -> bool
{
    fs::symlink_metadata(path).map(|metadata| metadata.file_type().is_symlink()).unwrap_or(false)
}

/// A symlinked dotfile is written through to its canonical destination while
/// leaving the link itself intact.
fn resolve_destination(path: &Path) -> Result<PathBuf>
{
    if is_symlink(path) {
        let canonical = fs::canonicalize(path).map_err(|error| Error::io(path, error))?;
        let metadata = fs::metadata(&canonical).map_err(|error| Error::io(&canonical, error))?;
        if !metadata.is_file() {
            return Err(Error::Other(format!("{} points to a non-regular file", path.display())));
        }
        if metadata.permissions().readonly() {
            return Err(Error::ExternallyManaged(path.to_path_buf()));
        }
        Ok(canonical)
    } else {
        Ok(path.to_path_buf())
    }
}

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> std::io::Result<()>
{
    fs::rename(source, destination)
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> std::io::Result<()>
{
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

    let source: Vec<u16> = source.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let destination: Vec<u16> = destination.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut delay_ms = 10u64;
    for attempt in 0..5 {
        let result = unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if result != 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        let retryable = matches!(
            err.raw_os_error(),
            Some(code) if code == ERROR_ACCESS_DENIED as i32 || code == ERROR_SHARING_VIOLATION as i32
        );
        if !retryable || attempt == 4 {
            return Err(err);
        }
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        delay_ms *= 2;
    }
    unreachable!()
}

#[cfg(unix)]
fn sync_parent(parent: &Path)
{
    if let Ok(file) = File::open(parent) {
        let _ = file.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent(_parent: &Path) {}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn atomic_write_respects_internal_symlink_policy_and_read_limit()
    {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.json");
        write_atomic_internal(&file, b"hello", true).unwrap();
        assert_eq!(read_optional(&file).unwrap(), Some(b"hello".to_vec()));
        assert!(read_optional_limited(&file, 3).is_err());
        assert_eq!(read_optional(&dir.path().join("absent")).unwrap(), None);

        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, PermissionsExt};
            let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);

            let target = dir.path().join("real.json");
            write_atomic(&target, b"v1", false).unwrap();
            let link = dir.path().join("link.json");
            symlink(&target, &link).unwrap();

            // Internal writer refuses symlinks; user dotfile writer follows them.
            assert!(matches!(write_atomic_internal(&link, b"evil", true), Err(Error::ExternallyManaged(_))));
            write_atomic(&link, b"v2", false).unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"v2");
            assert!(is_symlink(&link));
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_private_atomic_write_preserves_restrictive_existing_mode()
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        write_atomic(&file, b"a = 1\n", true).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        write_atomic(&file, b"a = 2\n", false).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
