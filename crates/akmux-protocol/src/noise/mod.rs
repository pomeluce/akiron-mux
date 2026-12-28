//! Spec-compliant `Noise_IK_25519_ChaChaPoly_SHA256` End-to-End Encryption (`spec.md` §5.2 / PLAN Step 3.1).
//!
//! Uses ONLY audited RustCrypto / dalek primitives (`x25519-dalek`, `chacha20poly1305`,
//! `sha2`, `hmac`, `zeroize`) with fixed prologue `"akmux-e2ee/1"` so Rust (`akmuxd`, `akmux`)
//! and Expo TypeScript (`@noble/curves`, `@noble/ciphers`, `@noble/hashes`) interoperate
//! byte-for-byte via shared golden test vectors (`tests/vectors/noise_ik_golden.json`).

mod cipher;
mod handshake;

pub use cipher::{decode_key32_b64url, CipherState, NoiseError, NoiseTransport, StaticKeypair, NOISE_PROTOCOL_NAME};
pub use handshake::{NoiseClientHelloPayload, NoiseIkInitiator, NoiseIkResponder, NoiseServerAckPayload};
