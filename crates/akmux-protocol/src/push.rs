//! Zero-Plaintext Encrypted Mobile Push Envelope (`spec.md` §12.2 / PLAN Step 3.6).
//!
//! Derives a dedicated per-device 32-byte `push_enc_key` from the X25519 static shared secret
//! using HKDF-SHA256 (`salt = "akmux-push/v1"`, `info = device_id`) and encrypts push notification
//! metadata with `ChaCha20-Poly1305` so APNs / FCM / Push Bridge NEVER observe plaintext titles,
//! paths, prompts, or thread IDs.

use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::noise::{NoiseError, StaticKeypair};

pub const PUSH_HKDF_SALT: &[u8] = b"akmux-push/v1";
pub const PUSH_AAD: &[u8] = b"akmux-push-envelope/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushEventKind
{
    InteractionAttention,
    CompletionAttention,
    ScheduledRunCompleted,
    ScheduledRunFailed,
}

/// Sensitive notification payload encrypted locally on `akmuxd` and decrypted ONLY on the target mobile device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushNotificationPayload
{
    pub host_id: String,
    pub host_name: String,
    pub event_kind: PushEventKind,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub approval_id: Option<String>,
    pub created_at: String,
}

/// Opaque envelope transmitted to the optional stateless Push Bridge / APNs / FCM.
/// Contains ZERO plaintext business metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpaquePushEnvelope
{
    pub device_push_token: String,
    /// Base64url(12-byte random nonce || ChaCha20-Poly1305 ciphertext+tag).
    pub ciphertext_blob: String,
}

/// Derives the 32-byte `push_enc_key` shared identically by `akmuxd` and the paired mobile device.
pub fn derive_push_encryption_key(local_static: &StaticKeypair, peer_static_pub: &[u8; 32], device_id: &str) -> Result<Zeroizing<[u8; 32]>, NoiseError>
{
    let shared = local_static.diffie_hellman(peer_static_pub)?;
    let hk = Hkdf::<Sha256>::new(Some(PUSH_HKDF_SALT), shared.as_ref());
    let mut key = Zeroizing::new([0u8; 32]);
    hk.expand(device_id.as_bytes(), key.as_mut())
        .map_err(|_| NoiseError::InvalidKey("HKDF push key expansion failed".into()))?;
    Ok(key)
}

pub fn encrypt_push_payload(push_key: &[u8; 32], device_push_token: String, payload: &PushNotificationPayload) -> Result<OpaquePushEnvelope, NoiseError>
{
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).map_err(|e| NoiseError::Random(e.to_string()))?;
    encrypt_push_payload_with_nonce(push_key, nonce, device_push_token, payload)
}

/// Deterministic helper used by cross-language Rust ↔ TypeScript golden tests.
pub fn encrypt_push_payload_with_nonce(push_key: &[u8; 32], nonce: [u8; 12], device_push_token: String, payload: &PushNotificationPayload)
    -> Result<OpaquePushEnvelope, NoiseError>
{
    let plaintext = serde_json::to_vec(payload).map_err(|_| NoiseError::AuthFailed)?;
    let cipher = ChaCha20Poly1305::new_from_slice(push_key).map_err(|_| NoiseError::InvalidKey("push cipher".into()))?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), Payload { msg: &plaintext, aad: PUSH_AAD })
        .map_err(|_| NoiseError::AuthFailed)?;
    let mut blob = Vec::with_capacity(12 + ct.len());
    blob.extend_from_slice(&nonce);
    blob.extend_from_slice(&ct);
    Ok(OpaquePushEnvelope {
        device_push_token,
        ciphertext_blob: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(blob),
    })
}

pub fn decrypt_push_payload(push_key: &[u8; 32], ciphertext_blob: &str) -> Result<PushNotificationPayload, NoiseError>
{
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(ciphertext_blob.trim())
        .map_err(|_| NoiseError::AuthFailed)?;
    if raw.len() < 12 + 16 {
        return Err(NoiseError::TruncatedMessage);
    }
    let cipher = ChaCha20Poly1305::new_from_slice(push_key).map_err(|_| NoiseError::InvalidKey("push cipher".into()))?;
    let pt = cipher
        .decrypt(Nonce::from_slice(&raw[..12]), Payload { msg: &raw[12..], aad: PUSH_AAD })
        .map_err(|_| NoiseError::AuthFailed)?;
    serde_json::from_slice(&pt).map_err(|_| NoiseError::AuthFailed)
}
