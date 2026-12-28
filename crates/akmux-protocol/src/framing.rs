use base64::Engine;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 8-byte stream prologue emitted by `akmuxd bridge-stdio` before framed traffic.
pub const BRIDGE_MAGIC: &[u8; 8] = b"AKMXBRG1";

/// Fixed Noise_IK_25519_ChaChaPoly_SHA256 prologue shared by Rust & TS clients.
pub const E2EE_PROLOGUE: &[u8] = b"akmux-e2ee/1";

/// Maximum framed message size (16 MiB) guarding against OOM attacks.
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum FrameChannel
{
    /// JSON-RPC requests/responses, approvals, cancellation.
    HighControl = 0,
    /// Streaming timeline deltas and host status heartbeats.
    NormalEvent = 1,
    /// Browser screencast frames, large diffs, attachment uploads.
    LowBinary = 2,
}

impl TryFrom<u8> for FrameChannel
{
    type Error = FramingError;

    fn try_from(value: u8) -> Result<Self, Self::Error>
    {
        match value {
            0 => Ok(Self::HighControl),
            1 => Ok(Self::NormalEvent),
            2 => Ok(Self::LowBinary),
            other => Err(FramingError::InvalidChannel(other)),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FramingError
{
    #[error("truncated frame header")]
    TruncatedHeader,
    #[error("truncated frame payload: need {needed} bytes, have {available}")]
    TruncatedPayload
    {
        needed: usize, available: usize
    },
    #[error("frame exceeds maximum size ({size} > {MAX_FRAME_LEN})")]
    FrameTooLarge
    {
        size: usize
    },
    #[error("invalid frame channel {0}")]
    InvalidChannel(u8),
    #[error("invalid pairing offer URI: {0}")]
    InvalidPairingOffer(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeFrame
{
    pub channel: FrameChannel,
    pub flags: u8,
    pub payload: Vec<u8>,
}

impl BridgeFrame
{
    pub fn control(payload: Vec<u8>) -> Self
    {
        Self {
            channel: FrameChannel::HighControl,
            flags: 0,
            payload,
        }
    }

    pub fn event(payload: Vec<u8>) -> Self
    {
        Self {
            channel: FrameChannel::NormalEvent,
            flags: 0,
            payload,
        }
    }

    pub fn binary(payload: Vec<u8>) -> Self
    {
        Self {
            channel: FrameChannel::LowBinary,
            flags: 0,
            payload,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, FramingError>
    {
        if self.payload.len() > MAX_FRAME_LEN {
            return Err(FramingError::FrameTooLarge { size: self.payload.len() });
        }
        let mut out = Vec::with_capacity(8 + self.payload.len());
        out.push(self.channel as u8);
        out.push(self.flags);
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&(self.payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    pub fn decode_header(header: [u8; 8]) -> Result<(FrameChannel, u8, usize), FramingError>
    {
        let channel = FrameChannel::try_from(header[0])?;
        let flags = header[1];
        let len = u32::from_be_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > MAX_FRAME_LEN {
            return Err(FramingError::FrameTooLarge { size: len });
        }
        Ok((channel, flags, len))
    }

    pub fn decode(bytes: &[u8]) -> Result<(Self, usize), FramingError>
    {
        if bytes.len() < 8 {
            return Err(FramingError::TruncatedHeader);
        }
        let header: [u8; 8] = bytes[..8].try_into().unwrap();
        let (channel, flags, len) = Self::decode_header(header)?;
        if bytes.len() < 8 + len {
            return Err(FramingError::TruncatedPayload {
                needed: 8 + len,
                available: bytes.len(),
            });
        }
        Ok((
            Self {
                channel,
                flags,
                payload: bytes[8..8 + len].to_vec(),
            },
            8 + len,
        ))
    }
}

/// Out-of-band pairing payload encoded into URL fragment `akmux://pair#offer=<base64url>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingOffer
{
    pub protocol_version: u32,
    pub host_id: String,
    pub host_display_name: String,
    /// Base64url-encoded 32-byte X25519 static public key of `akmuxd`.
    pub host_static_pubkey: String,
    /// High-entropy single-use token (60s TTL).
    pub pairing_token: String,
    /// Direct LAN / Tailscale / WireGuard / domain `host:port` or `ws://` endpoints.
    #[serde(default)]
    pub direct_endpoints: Vec<String>,
    /// Optional zero-knowledge E2EE relay URL.
    #[serde(default)]
    pub relay_url: Option<String>,
    /// RFC3339 expiration timestamp.
    pub expires_at: String,
}

impl PairingOffer
{
    pub const URI_PREFIX: &'static str = "akmux://pair#offer=";

    pub fn encode_uri(&self) -> Result<String, FramingError>
    {
        let json = serde_json::to_vec(self).map_err(|err| FramingError::InvalidPairingOffer(err.to_string()))?;
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json);
        Ok(format!("{}{}", Self::URI_PREFIX, encoded))
    }

    pub fn decode_uri(uri: &str) -> Result<Self, FramingError>
    {
        let trimmed = uri.trim();
        let encoded = trimmed
            .strip_prefix(Self::URI_PREFIX)
            .ok_or_else(|| FramingError::InvalidPairingOffer("missing akmux://pair#offer= prefix".to_owned()))?;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|err| FramingError::InvalidPairingOffer(err.to_string()))?;
        serde_json::from_slice(&bytes).map_err(|err| FramingError::InvalidPairingOffer(err.to_string()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizedDeviceInfo
{
    pub device_id: String,
    pub device_name: String,
    pub device_platform: String,
    pub device_static_pubkey: String,
    pub paired_at: String,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub push_registered: bool,
}
