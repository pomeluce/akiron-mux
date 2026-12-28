//! Persistent and in-memory Desktop X25519 device identity storage (`PLAN.md` Step 3.1.2).

use std::path::PathBuf;
use std::sync::Mutex;

use akmux_protocol::{RpcError, RpcErrorCode, StaticKeypair};

/// Seam for persisting Desktop's static X25519 `Device Identity` across restarts (`PLAN.md` Step 3.1.2).
pub trait DeviceIdentityStore: Send + Sync
{
    fn load_or_create(&self) -> Result<(String, StaticKeypair), RpcError>;
}

/// Persistent `0600` file-backed Desktop device identity adapter.
pub struct FileDeviceIdentityStore
{
    path: PathBuf,
}

impl FileDeviceIdentityStore
{
    pub fn default_location() -> Self
    {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("akmux");
        Self {
            path: base.join("desktop-device-keypair.json"),
        }
    }

    pub fn new(path: PathBuf) -> Self
    {
        Self { path }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedDesktopDeviceIdentity
{
    device_id: String,
    secret_key_b64url: String,
}

impl DeviceIdentityStore for FileDeviceIdentityStore
{
    fn load_or_create(&self) -> Result<(String, StaticKeypair), RpcError>
    {
        if self.path.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = std::fs::metadata(&self.path) {
                    if (meta.permissions().mode() & 0o077) != 0 {
                        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
                    }
                }
            }
            let raw = std::fs::read_to_string(&self.path).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to read device keypair: {e}")))?;
            let parsed: PersistedDesktopDeviceIdentity = serde_json::from_str(&raw).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("corrupt device keypair: {e}")))?;
            let kp = StaticKeypair::from_secret_b64url(&parsed.secret_key_b64url).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
            return Ok((parsed.device_id, kp));
        }
        let kp = StaticKeypair::generate().map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let fp: String = kp.public_key_b64url().chars().take(10).collect();
        let device_id = format!("desktop-{fp}");
        let payload = PersistedDesktopDeviceIdentity {
            device_id: device_id.clone(),
            secret_key_b64url: kp.secret_key_b64url().to_string(),
        };
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(&self.path)
                .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to write device keypair: {e}")))?;
            file.write_all(&bytes)
                .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to write device keypair: {e}")))?;
        }
        #[cfg(not(unix))]
        {
            std::fs::write(&self.path, &bytes).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("failed to write device keypair: {e}")))?;
        }
        Ok((device_id, kp))
    }
}

/// Deterministic in-memory device identity adapter for headless Desktop tests.
#[derive(Default)]
pub struct InMemoryDeviceIdentityStore
{
    cached: Mutex<Option<(String, StaticKeypair)>>,
}

impl DeviceIdentityStore for InMemoryDeviceIdentityStore
{
    fn load_or_create(&self) -> Result<(String, StaticKeypair), RpcError>
    {
        let mut g = self.cached.lock().map_err(|_| RpcError::new(RpcErrorCode::Internal, "identity lock poisoned"))?;
        if let Some(pair) = g.as_ref() {
            return Ok(pair.clone());
        }
        let kp = StaticKeypair::generate().map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        let pair = ("desktop-mem-1".to_owned(), kp);
        *g = Some(pair.clone());
        Ok(pair)
    }
}
