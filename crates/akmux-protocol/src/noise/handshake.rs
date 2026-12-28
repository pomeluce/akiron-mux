use base64::Engine;
use serde::{Deserialize, Serialize};

use super::cipher::{NoiseError, NoiseTransport, StaticKeypair, SymmetricState};
use crate::framing::E2EE_PROLOGUE;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoiseClientHelloPayload
{
    pub device_id: String,
    pub device_name: String,
    pub device_platform: String,
    #[serde(default)]
    pub pairing_token: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoiseServerAckPayload
{
    pub host_id: String,
    pub protocol_version: u32,
    pub accepted: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Initiator side (Desktop / Expo Mobile client) of `Noise_IK_25519_ChaChaPoly_SHA256`.
pub struct NoiseIkInitiator
{
    state: SymmetricState,
    local_static: StaticKeypair,
    local_ephemeral: StaticKeypair,
    remote_static_pub: [u8; 32],
}

impl NoiseIkInitiator
{
    pub fn initiate(local_static: StaticKeypair, remote_static_pub: [u8; 32], payload: &[u8]) -> Result<(Self, Vec<u8>), NoiseError>
    {
        let ephemeral = StaticKeypair::generate()?;
        Self::initiate_with_ephemeral(local_static, ephemeral, remote_static_pub, payload)
    }

    /// Deterministic constructor used by cross-language golden test vectors.
    pub fn initiate_with_ephemeral(local_static: StaticKeypair, local_ephemeral: StaticKeypair, remote_static_pub: [u8; 32], payload: &[u8])
        -> Result<(Self, Vec<u8>), NoiseError>
    {
        let mut st = SymmetricState::new_noise_ik(E2EE_PROLOGUE, &remote_static_pub);
        let mut msg1 = Vec::with_capacity(32 + 48 + payload.len() + 16);

        // -> e
        let e_pub = *local_ephemeral.public_bytes();
        st.mix_hash(&e_pub);
        msg1.extend_from_slice(&e_pub);

        // -> es
        let es = local_ephemeral.diffie_hellman(&remote_static_pub)?;
        st.mix_key(es.as_ref());

        // -> s (encrypted under es)
        let enc_s = st.encrypt_and_hash(local_static.public_bytes())?;
        msg1.extend_from_slice(&enc_s);

        // -> ss
        let ss = local_static.diffie_hellman(&remote_static_pub)?;
        st.mix_key(ss.as_ref());

        // -> encrypted payload
        let enc_payload = st.encrypt_and_hash(payload)?;
        msg1.extend_from_slice(&enc_payload);

        Ok((
            Self {
                state: st,
                local_static,
                local_ephemeral,
                remote_static_pub,
            },
            msg1,
        ))
    }

    pub fn complete(mut self, msg2: &[u8]) -> Result<(NoiseTransport, Vec<u8>), NoiseError>
    {
        if msg2.len() < 32 + 16 {
            return Err(NoiseError::TruncatedMessage);
        }
        let re_pub: [u8; 32] = msg2[..32].try_into().unwrap();
        self.state.mix_hash(&re_pub);

        // <- ee
        let ee = self.local_ephemeral.diffie_hellman(&re_pub)?;
        self.state.mix_key(ee.as_ref());

        // <- se
        let se = self.local_static.diffie_hellman(&re_pub)?;
        self.state.mix_key(se.as_ref());

        // <- payload
        let payload = self.state.decrypt_and_hash(&msg2[32..])?;
        let handshake_hash = self.state.h;
        let (send, recv) = self.state.split();

        Ok((
            NoiseTransport {
                send,
                recv,
                remote_static_pub: self.remote_static_pub,
                handshake_hash,
            },
            payload,
        ))
    }
}

/// Responder side (`akmuxd` Host Daemon) of `Noise_IK_25519_ChaChaPoly_SHA256`.
pub struct NoiseIkResponder
{
    state: SymmetricState,
    remote_ephemeral_pub: [u8; 32],
    remote_static_pub: [u8; 32],
}

impl NoiseIkResponder
{
    pub fn read_message1(local_static: StaticKeypair, msg1: &[u8]) -> Result<(Self, Vec<u8>), NoiseError>
    {
        // Minimum size: 32 (e) + 48 (encrypted s) + 16 (empty payload tag) = 96 bytes
        if msg1.len() < 96 {
            return Err(NoiseError::TruncatedMessage);
        }
        let mut st = SymmetricState::new_noise_ik(E2EE_PROLOGUE, local_static.public_bytes());

        // <- e
        let ie_pub: [u8; 32] = msg1[..32].try_into().unwrap();
        st.mix_hash(&ie_pub);

        // <- es
        let es = local_static.diffie_hellman(&ie_pub)?;
        st.mix_key(es.as_ref());

        // <- s
        let s_plain = st.decrypt_and_hash(&msg1[32..80])?;
        if s_plain.len() != 32 {
            return Err(NoiseError::AuthFailed);
        }
        let remote_static_pub: [u8; 32] = s_plain.try_into().unwrap();

        // <- ss
        let ss = local_static.diffie_hellman(&remote_static_pub)?;
        st.mix_key(ss.as_ref());

        // <- payload
        let payload = st.decrypt_and_hash(&msg1[80..])?;

        Ok((
            Self {
                state: st,
                remote_ephemeral_pub: ie_pub,
                remote_static_pub,
            },
            payload,
        ))
    }

    pub fn remote_static_pubkey(&self) -> &[u8; 32]
    {
        &self.remote_static_pub
    }

    pub fn remote_static_pubkey_b64url(&self) -> String
    {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.remote_static_pub)
    }

    pub fn write_message2(self, payload: &[u8]) -> Result<(NoiseTransport, Vec<u8>), NoiseError>
    {
        let ephemeral = StaticKeypair::generate()?;
        self.write_message2_with_ephemeral(ephemeral, payload)
    }

    /// Deterministic responder constructor used by cross-language golden test vectors.
    pub fn write_message2_with_ephemeral(mut self, local_ephemeral: StaticKeypair, payload: &[u8]) -> Result<(NoiseTransport, Vec<u8>), NoiseError>
    {
        let mut msg2 = Vec::with_capacity(32 + payload.len() + 16);

        // -> e
        let re_pub = *local_ephemeral.public_bytes();
        self.state.mix_hash(&re_pub);
        msg2.extend_from_slice(&re_pub);

        // -> ee
        let ee = local_ephemeral.diffie_hellman(&self.remote_ephemeral_pub)?;
        self.state.mix_key(ee.as_ref());

        // -> se
        let se = local_ephemeral.diffie_hellman(&self.remote_static_pub)?;
        self.state.mix_key(se.as_ref());

        // -> payload
        let enc_payload = self.state.encrypt_and_hash(payload)?;
        msg2.extend_from_slice(&enc_payload);

        let handshake_hash = self.state.h;
        let (recv, send) = self.state.split();

        Ok((
            NoiseTransport {
                send,
                recv,
                remote_static_pub: self.remote_static_pub,
                handshake_hash,
            },
            msg2,
        ))
    }
}
