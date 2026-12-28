use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

type HmacSha256 = Hmac<Sha256>;

/// Exact 32-byte Noise protocol name (`Noise_IK_25519_ChaChaPoly_SHA256`).
pub const NOISE_PROTOCOL_NAME: &[u8; 32] = b"Noise_IK_25519_ChaChaPoly_SHA256";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NoiseError
{
    #[error("OS CSPRNG error: {0}")]
    Random(String),
    #[error("invalid key material: {0}")]
    InvalidKey(String),
    #[error("truncated Noise handshake message")]
    TruncatedMessage,
    #[error("Noise AEAD decryption/authentication failed")]
    AuthFailed,
    #[error("nonce overflow or replay detected (expected {expected}, got {received})")]
    ReplayOrNonce
    {
        expected: u64, received: u64
    },
}

/// Static X25519 keypair whose private scalar is zeroized on drop and never printed in `Debug`.
#[derive(Clone)]
pub struct StaticKeypair
{
    secret: Zeroizing<[u8; 32]>,
    public: [u8; 32],
}

impl std::fmt::Debug for StaticKeypair
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result
    {
        f.debug_struct("StaticKeypair")
            .field("public_b64url", &self.public_key_b64url())
            .field("secret", &"••••")
            .finish()
    }
}

impl StaticKeypair
{
    pub fn generate() -> Result<Self, NoiseError>
    {
        let mut raw = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(raw.as_mut()).map_err(|e| NoiseError::Random(e.to_string()))?;
        Ok(Self::from_secret_bytes(*raw))
    }

    pub fn from_secret_bytes(secret_bytes: [u8; 32]) -> Self
    {
        let secret = StaticSecret::from(secret_bytes);
        let public = PublicKey::from(&secret).to_bytes();
        Self {
            secret: Zeroizing::new(secret.to_bytes()),
            public,
        }
    }

    pub fn from_secret_b64url(encoded: &str) -> Result<Self, NoiseError>
    {
        let raw = decode_key32_b64url(encoded)?;
        Ok(Self::from_secret_bytes(*raw))
    }

    pub fn secret_bytes(&self) -> &[u8; 32]
    {
        &self.secret
    }

    pub fn public_bytes(&self) -> &[u8; 32]
    {
        &self.public
    }

    pub fn secret_key_b64url(&self) -> Zeroizing<String>
    {
        Zeroizing::new(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(*self.secret))
    }

    pub fn public_key_b64url(&self) -> String
    {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.public)
    }

    /// Computes X25519 Diffie-Hellman and rejects non-contributory (low-order / all-zero)
    /// shared secrets per RFC 7748 §6.1 & Noise Rev 34 §4.1.
    pub fn diffie_hellman(&self, peer_public: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>, NoiseError>
    {
        let s = StaticSecret::from(*self.secret);
        let p = PublicKey::from(*peer_public);
        let shared = s.diffie_hellman(&p);
        if !shared.was_contributory() {
            return Err(NoiseError::InvalidKey("non-contributory X25519 low-order public key".into()));
        }
        Ok(Zeroizing::new(shared.to_bytes()))
    }
}

pub fn decode_key32_b64url(encoded: &str) -> Result<Zeroizing<[u8; 32]>, NoiseError>
{
    let bytes = Zeroizing::new(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .map_err(|e| NoiseError::InvalidKey(e.to_string()))?,
    );
    if bytes.len() != 32 {
        return Err(NoiseError::InvalidKey(format!("expected 32 bytes, got {}", bytes.len())));
    }
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Noise `SymmetricState` (Rev 34) with SHA-256 + HKDF-SHA256 + ChaCha20-Poly1305.
pub(super) struct SymmetricState
{
    pub(super) h: [u8; 32],
    ck: Zeroizing<[u8; 32]>,
    k: Option<Zeroizing<[u8; 32]>>,
    n: u64,
}

impl SymmetricState
{
    pub(super) fn new_noise_ik(prologue: &[u8], responder_static_pub: &[u8; 32]) -> Self
    {
        // Protocol name is exactly 32 bytes -> h = ck = NOISE_PROTOCOL_NAME directly per Noise spec §5.2
        let mut st = Self {
            h: *NOISE_PROTOCOL_NAME,
            ck: Zeroizing::new(*NOISE_PROTOCOL_NAME),
            k: None,
            n: 0,
        };
        st.mix_hash(prologue);
        st.mix_hash(responder_static_pub);
        st
    }

    pub(super) fn mix_hash(&mut self, data: &[u8])
    {
        let mut hasher = Sha256::new();
        hasher.update(self.h);
        hasher.update(data);
        self.h = hasher.finalize().into();
    }

    pub(super) fn mix_key(&mut self, input_key_material: &[u8])
    {
        let (ck, temp_k) = noise_hkdf_2(&self.ck, input_key_material);
        self.ck = ck;
        self.k = Some(temp_k);
        self.n = 0;
    }

    pub(super) fn encrypt_and_hash(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError>
    {
        let out = match &self.k {
            Some(key) => {
                let ct = chacha_encrypt(key, self.n, &self.h, plaintext)?;
                self.n = self.n.checked_add(1).ok_or(NoiseError::ReplayOrNonce {
                    expected: u64::MAX,
                    received: u64::MAX,
                })?;
                ct
            }
            None => plaintext.to_vec(),
        };
        self.mix_hash(&out);
        Ok(out)
    }

    pub(super) fn decrypt_and_hash(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError>
    {
        let out = match &self.k {
            Some(key) => {
                let pt = chacha_decrypt(key, self.n, &self.h, ciphertext)?;
                self.n = self.n.checked_add(1).ok_or(NoiseError::ReplayOrNonce {
                    expected: u64::MAX,
                    received: u64::MAX,
                })?;
                pt
            }
            None => ciphertext.to_vec(),
        };
        self.mix_hash(ciphertext);
        Ok(out)
    }

    pub(super) fn split(self) -> (CipherState, CipherState)
    {
        let (k1, k2) = noise_hkdf_2(&self.ck, &[]);
        (CipherState::new(k1), CipherState::new(k2))
    }
}

/// Unidirectional Noise transport `CipherState` with strict monotonic nonce checking (anti-replay).
pub struct CipherState
{
    key: Zeroizing<[u8; 32]>,
    next_nonce: u64,
}

impl CipherState
{
    fn new(key: Zeroizing<[u8; 32]>) -> Self
    {
        Self { key, next_nonce: 0 }
    }

    /// Encrypts `plaintext` with the next sequential nonce, prefixing the 8-byte little-endian nonce
    /// so peers verify exact sequence ordering and reject replays/reordering.
    pub fn encrypt_frame(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError>
    {
        let nonce = self.next_nonce;
        self.next_nonce = self.next_nonce.checked_add(1).ok_or(NoiseError::ReplayOrNonce {
            expected: u64::MAX,
            received: u64::MAX,
        })?;
        let ct = chacha_encrypt(&self.key, nonce, &[], plaintext)?;
        let mut out = Vec::with_capacity(8 + ct.len());
        out.extend_from_slice(&nonce.to_le_bytes());
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// Decrypts a framed message enforcing strict monotonic `nonce == expected_nonce` (rejects replays!).
    pub fn decrypt_frame(&mut self, frame: &[u8]) -> Result<Vec<u8>, NoiseError>
    {
        if frame.len() < 8 + 16 {
            return Err(NoiseError::TruncatedMessage);
        }
        let received = u64::from_le_bytes(frame[..8].try_into().unwrap());
        if received != self.next_nonce {
            return Err(NoiseError::ReplayOrNonce {
                expected: self.next_nonce,
                received,
            });
        }
        let pt = chacha_decrypt(&self.key, received, &[], &frame[8..])?;
        self.next_nonce = self.next_nonce.checked_add(1).ok_or(NoiseError::ReplayOrNonce { expected: u64::MAX, received })?;
        Ok(pt)
    }
}

/// Completed bidirectional E2EE transport session after `Noise_IK` handshake.
pub struct NoiseTransport
{
    pub(super) send: CipherState,
    pub(super) recv: CipherState,
    pub(super) remote_static_pub: [u8; 32],
    pub(super) handshake_hash: [u8; 32],
}

impl NoiseTransport
{
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, NoiseError>
    {
        self.send.encrypt_frame(plaintext)
    }

    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError>
    {
        self.recv.decrypt_frame(ciphertext)
    }

    pub fn remote_static_pubkey(&self) -> &[u8; 32]
    {
        &self.remote_static_pub
    }

    pub fn remote_static_pubkey_b64url(&self) -> String
    {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.remote_static_pub)
    }

    pub fn handshake_hash(&self) -> &[u8; 32]
    {
        &self.handshake_hash
    }

    /// Splits transport into independent unidirectional `(send, recv)` cipher states
    /// for concurrent full-duplex I/O without mutex contention.
    pub fn into_split(self) -> (CipherState, CipherState, [u8; 32], [u8; 32])
    {
        (self.send, self.recv, self.remote_static_pub, self.handshake_hash)
    }
}

/// Noise standard HKDF-SHA256 returning `(output1, output2)` per Noise Rev 34 §4.3.
fn noise_hkdf_2(chaining_key: &[u8; 32], input_key_material: &[u8]) -> (Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>)
{
    let mut temp_key = hmac_sha256(chaining_key, input_key_material);
    let out1 = hmac_sha256(&temp_key, &[0x01]);
    let mut buf2 = [0u8; 33];
    buf2[..32].copy_from_slice(&out1);
    buf2[32] = 0x02;
    let out2 = hmac_sha256(&temp_key, &buf2);
    temp_key.zeroize();
    buf2.zeroize();
    (Zeroizing::new(out1), Zeroizing::new(out2))
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32]
{
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

fn noise_nonce(n: u64) -> [u8; 12]
{
    // Noise ChaChaPoly nonce: 4 zero bytes followed by 8-byte little-endian counter
    let mut nonce = [0u8; 12];
    nonce[4..12].copy_from_slice(&n.to_le_bytes());
    nonce
}

fn chacha_encrypt(key: &[u8; 32], n: u64, ad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, NoiseError>
{
    let cipher = ChaCha20Poly1305::new_from_slice(key).map_err(|_| NoiseError::InvalidKey("chacha key".into()))?;
    let nonce_bytes = noise_nonce(n);
    cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), Payload { msg: plaintext, aad: ad })
        .map_err(|_| NoiseError::AuthFailed)
}

fn chacha_decrypt(key: &[u8; 32], n: u64, ad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, NoiseError>
{
    let cipher = ChaCha20Poly1305::new_from_slice(key).map_err(|_| NoiseError::InvalidKey("chacha key".into()))?;
    let nonce_bytes = noise_nonce(n);
    cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), Payload { msg: ciphertext, aad: ad })
        .map_err(|_| NoiseError::AuthFailed)
}
