//! Host E2EE identity persistence (`0600`), 60-second single-use Pairing Offers,
//! active E2EE device session kick registry, and zero-plaintext Push Notification router.

mod push;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use akmux_protocol::*;
use base64::Engine;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

pub use push::{HttpPushBridgeAdapter, PushDeliveryTransport, PushNotifier, PushRouterConfig};

const DEFAULT_PAIRING_TTL_SECS: i64 = 60;

#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
struct PersistedHostKeypair
{
    secret_key_b64url: String,
    public_key_b64url: String,
}

/// Loads or creates the persistent Host static X25519 keypair at `<data_dir>/host-keypair.json`
/// with strict `0600` permissions (never printed to logs; all secret buffers zeroized on drop).
pub fn load_or_create_host_keypair(data_dir: &Path) -> Result<StaticKeypair, String>
{
    let path = data_dir.join("host-keypair.json");
    if path.is_file() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(&path) {
                let mode = meta.permissions().mode() & 0o777;
                if mode & 0o077 != 0 {
                    return Err(format!("refusing to load world/group-readable host keypair {} (mode {:o})", path.display(), mode));
                }
            }
        }
        let raw = Zeroizing::new(std::fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?);
        let parsed: PersistedHostKeypair = serde_json::from_str(&raw).map_err(|e| format!("corrupt host keypair {}: {e}", path.display()))?;
        let kp = StaticKeypair::from_secret_b64url(&parsed.secret_key_b64url).map_err(|e| e.to_string())?;
        if kp.public_key_b64url() != parsed.public_key_b64url {
            return Err("corrupt host keypair: stored public key does not match secret scalar".into());
        }
        return Ok(kp);
    }
    let kp = StaticKeypair::generate().map_err(|e| e.to_string())?;
    let payload = PersistedHostKeypair {
        secret_key_b64url: kp.secret_key_b64url().to_string(),
        public_key_b64url: kp.public_key_b64url(),
    };
    let bytes = Zeroizing::new(serde_json::to_vec_pretty(&payload).map_err(|e| e.to_string())?);
    akmux_config::core::files::write_atomic_internal(&path, &bytes, true).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(kp)
}

#[derive(Clone, Debug)]
struct PendingPairing
{
    expires_at: DateTime<Utc>,
}

#[derive(Clone, Debug)]
pub struct PairingOfferRequest
{
    pub host_id: String,
    pub host_display_name: String,
    pub host_static_pubkey: String,
    pub direct_endpoints: Vec<String>,
    pub relay_url: Option<String>,
    pub ttl_secs: Option<i64>,
}

/// Manages short-lived (60s), single-use Pairing Offers.
/// Generating a fresh QR offer immediately invalidates any prior unused token (`PLAN.md` Step 3.3).
#[derive(Default)]
pub struct PairingManager
{
    pending: Mutex<HashMap<String, PendingPairing>>,
}

impl PairingManager
{
    pub fn new() -> Self
    {
        Self::default()
    }

    pub fn create_offer(&self, req: PairingOfferRequest, now: DateTime<Utc>) -> Result<PairingOffer, String>
    {
        let mut raw_tok = [0u8; 24];
        getrandom::getrandom(&mut raw_tok).map_err(|e| format!("csprng error: {e}"))?;
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw_tok);
        let ttl = req.ttl_secs.unwrap_or(DEFAULT_PAIRING_TTL_SECS).clamp(5, 300);
        let expires_at = now + ChronoDuration::seconds(ttl);

        {
            let mut map = self.pending.lock().map_err(|_| "pairing lock poisoned".to_owned())?;
            // Refreshing a QR offer invalidates previous unconsumed tokens immediately.
            map.clear();
            map.insert(token.clone(), PendingPairing { expires_at });
        }

        Ok(PairingOffer {
            protocol_version: PROTOCOL_VERSION,
            host_id: req.host_id,
            host_display_name: req.host_display_name,
            host_static_pubkey: req.host_static_pubkey,
            pairing_token: token,
            direct_endpoints: req.direct_endpoints,
            relay_url: req.relay_url,
            expires_at: expires_at.to_rfc3339(),
        })
    }

    /// Atomically consumes a one-time pairing token iff it exists and has not expired.
    pub fn consume_token(&self, token: &str, now: DateTime<Utc>) -> Result<(), String>
    {
        let mut map = self.pending.lock().map_err(|_| "pairing lock poisoned".to_owned())?;
        let Some(entry) = map.remove(token) else {
            return Err("invalid or already-used pairing token".into());
        };
        if now > entry.expires_at {
            return Err("pairing token expired".into());
        }
        Ok(())
    }

    pub fn active_token_count(&self) -> usize
    {
        self.pending.lock().map(|m| m.len()).unwrap_or(0)
    }
}

type DeviceSessionMap = HashMap<String, Vec<(u64, oneshot::Sender<()>)>>;

/// Tracks active remote E2EE sessions by `device_id` so `RevokeAuthorizedDevice`
/// disconnects live connections immediately (`PLAN.md` Step 3.1.4).
#[derive(Default)]
pub struct ActiveSessionRegistry
{
    next_id: AtomicU64,
    sessions: Mutex<DeviceSessionMap>,
}

impl ActiveSessionRegistry
{
    pub fn new() -> Self
    {
        Self::default()
    }

    pub fn register(&self, device_id: &str) -> (u64, oneshot::Receiver<()>)
    {
        let sid = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        if let Ok(mut map) = self.sessions.lock() {
            map.entry(device_id.to_owned()).or_default().push((sid, tx));
        }
        (sid, rx)
    }

    pub fn unregister(&self, device_id: &str, session_id: u64)
    {
        if let Ok(mut map) = self.sessions.lock() {
            if let Some(list) = map.get_mut(device_id) {
                list.retain(|(id, _)| *id != session_id);
                if list.is_empty() {
                    map.remove(device_id);
                }
            }
        }
    }

    /// Immediately kicks every active E2EE session belonging to `device_id`.
    pub fn kick_device(&self, device_id: &str) -> usize
    {
        let removed = self.sessions.lock().ok().and_then(|mut map| map.remove(device_id)).unwrap_or_default();
        let count = removed.len();
        for (_, tx) in removed {
            let _ = tx.send(());
        }
        count
    }

    pub fn active_count_for_device(&self, device_id: &str) -> usize
    {
        self.sessions.lock().ok().and_then(|m| m.get(device_id).map(Vec::len)).unwrap_or(0)
    }
}
