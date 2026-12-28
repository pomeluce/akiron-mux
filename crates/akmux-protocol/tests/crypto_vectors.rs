//! Cross-language cryptographic test vectors & security invariants for:
//! - `Noise_IK_25519_ChaChaPoly_SHA256` (`tests/vectors/noise_ik_golden.json`)
//! - Zero-plaintext Encrypted Push Envelopes (`tests/vectors/push_crypto_golden.json`)

use std::path::PathBuf;

use akmux_protocol::*;
use base64::Engine;
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct NoiseIkGoldenVector
{
    protocol_name: String,
    prologue: String,
    initiator_static_secret_b64url: String,
    initiator_static_pub_b64url: String,
    responder_static_secret_b64url: String,
    responder_static_pub_b64url: String,
    initiator_ephemeral_secret_b64url: String,
    responder_ephemeral_secret_b64url: String,
    msg1_payload_utf8: String,
    msg2_payload_utf8: String,
    msg1_b64url: String,
    msg2_b64url: String,
    handshake_hash_b64url: String,
    c2s_msg0_plain_utf8: String,
    c2s_msg0_cipher_b64url: String,
    c2s_msg1_plain_utf8: String,
    c2s_msg1_cipher_b64url: String,
    s2c_msg0_plain_utf8: String,
    s2c_msg0_cipher_b64url: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PushCryptoGoldenVector
{
    salt: String,
    aad: String,
    device_id: String,
    host_static_secret_b64url: String,
    host_static_pub_b64url: String,
    device_static_secret_b64url: String,
    device_static_pub_b64url: String,
    nonce_b64url: String,
    derived_push_key_b64url: String,
    payload: PushNotificationPayload,
    ciphertext_blob: String,
}

fn vectors_dir() -> PathBuf
{
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors")
}

fn b64(bytes: &[u8]) -> String
{
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

#[test]
fn noise_ik_handshake_transport_anti_replay_and_golden_vector()
{
    // Deterministic 32-byte test keys (NEVER used in production)
    let i_static = StaticKeypair::from_secret_bytes([0x11; 32]);
    let r_static = StaticKeypair::from_secret_bytes([0x22; 32]);
    let i_ephem = StaticKeypair::from_secret_bytes([0x33; 32]);
    let r_ephem = StaticKeypair::from_secret_bytes([0x44; 32]);

    let msg1_plain = r#"{"device_id":"dev-ios-1","device_name":"iPhone","device_platform":"ios","pairing_token":"tok-golden"}"#;
    let msg2_plain = r#"{"host_id":"host-dev","protocol_version":1,"accepted":true,"reason":null}"#;

    let (initiator, msg1) = NoiseIkInitiator::initiate_with_ephemeral(i_static.clone(), i_ephem.clone(), *r_static.public_bytes(), msg1_plain.as_bytes()).unwrap();

    // Tampered msg1 MUST fail authentication
    let mut bad_msg1 = msg1.clone();
    let last = bad_msg1.len() - 1;
    bad_msg1[last] ^= 0x01;
    assert_eq!(NoiseIkResponder::read_message1(r_static.clone(), &bad_msg1).err(), Some(NoiseError::AuthFailed));

    // Wrong responder static key MUST fail authentication
    let wrong_r = StaticKeypair::from_secret_bytes([0x99; 32]);
    assert_eq!(NoiseIkResponder::read_message1(wrong_r, &msg1).err(), Some(NoiseError::AuthFailed));

    // Legitimate responder reads msg1 and writes msg2
    let (responder, recv_msg1_plain) = NoiseIkResponder::read_message1(r_static.clone(), &msg1).unwrap();
    assert_eq!(recv_msg1_plain, msg1_plain.as_bytes());
    assert_eq!(responder.remote_static_pubkey(), i_static.public_bytes());

    let (mut r_transport, msg2) = responder.write_message2_with_ephemeral(r_ephem.clone(), msg2_plain.as_bytes()).unwrap();
    let (mut i_transport, recv_msg2_plain) = initiator.complete(&msg2).unwrap();
    assert_eq!(recv_msg2_plain, msg2_plain.as_bytes());
    assert_eq!(i_transport.handshake_hash(), r_transport.handshake_hash());

    // Transport encryption/decryption both directions
    let c2s_0_plain = r#"{"method":"host_ping"}"#;
    let c2s_0_ct = i_transport.encrypt(c2s_0_plain.as_bytes()).unwrap();
    assert_eq!(r_transport.decrypt(&c2s_0_ct).unwrap(), c2s_0_plain.as_bytes());

    // Replaying c2s_0 MUST be rejected with ReplayOrNonce!
    assert_eq!(r_transport.decrypt(&c2s_0_ct), Err(NoiseError::ReplayOrNonce { expected: 1, received: 0 }));

    let c2s_1_plain = r#"{"method":"list_threads"}"#;
    let c2s_1_ct = i_transport.encrypt(c2s_1_plain.as_bytes()).unwrap();

    // Tampered transport frame MUST be rejected with AuthFailed (without advancing nonce)
    let mut tampered = c2s_1_ct.clone();
    tampered[12] ^= 0x80;
    assert_eq!(r_transport.decrypt(&tampered), Err(NoiseError::AuthFailed));
    assert_eq!(r_transport.decrypt(&c2s_1_ct).unwrap(), c2s_1_plain.as_bytes());

    let s2c_0_plain = r#"{"ok":true,"host":"host-dev"}"#;
    let s2c_0_ct = r_transport.encrypt(s2c_0_plain.as_bytes()).unwrap();
    assert_eq!(i_transport.decrypt(&s2c_0_ct).unwrap(), s2c_0_plain.as_bytes());

    let computed = NoiseIkGoldenVector {
        protocol_name: std::str::from_utf8(NOISE_PROTOCOL_NAME).unwrap().to_owned(),
        prologue: std::str::from_utf8(E2EE_PROLOGUE).unwrap().to_owned(),
        initiator_static_secret_b64url: i_static.secret_key_b64url().to_string(),
        initiator_static_pub_b64url: i_static.public_key_b64url(),
        responder_static_secret_b64url: r_static.secret_key_b64url().to_string(),
        responder_static_pub_b64url: r_static.public_key_b64url(),
        initiator_ephemeral_secret_b64url: i_ephem.secret_key_b64url().to_string(),
        responder_ephemeral_secret_b64url: r_ephem.secret_key_b64url().to_string(),
        msg1_payload_utf8: msg1_plain.to_owned(),
        msg2_payload_utf8: msg2_plain.to_owned(),
        msg1_b64url: b64(&msg1),
        msg2_b64url: b64(&msg2),
        handshake_hash_b64url: b64(i_transport.handshake_hash()),
        c2s_msg0_plain_utf8: c2s_0_plain.to_owned(),
        c2s_msg0_cipher_b64url: b64(&c2s_0_ct),
        c2s_msg1_plain_utf8: c2s_1_plain.to_owned(),
        c2s_msg1_cipher_b64url: b64(&c2s_1_ct),
        s2c_msg0_plain_utf8: s2c_0_plain.to_owned(),
        s2c_msg0_cipher_b64url: b64(&s2c_0_ct),
    };

    let path = vectors_dir().join("noise_ik_golden.json");
    if std::env::var("AKMUX_UPDATE_VECTORS").as_deref() == Ok("1") {
        std::fs::write(&path, serde_json::to_string_pretty(&computed).unwrap() + "\n").unwrap();
    }
    let expected: NoiseIkGoldenVector = serde_json::from_str(&std::fs::read_to_string(&path).expect("noise_ik_golden.json")).unwrap();
    assert_eq!(computed, expected);
}

#[test]
fn push_encryption_zero_plaintext_and_golden_vector()
{
    let host_kp = StaticKeypair::from_secret_bytes([0x22; 32]);
    let dev_kp = StaticKeypair::from_secret_bytes([0x11; 32]);
    let device_id = "dev-ios-1";
    let nonce = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C];

    let host_key = derive_push_encryption_key(&host_kp, dev_kp.public_bytes(), device_id).unwrap();
    let dev_key = derive_push_encryption_key(&dev_kp, host_kp.public_bytes(), device_id).unwrap();
    assert_eq!(*host_key, *dev_key);

    let payload = PushNotificationPayload {
        host_id: "host-dev".into(),
        host_name: "DevWorkstation".into(),
        event_kind: PushEventKind::InteractionAttention,
        title: "Approve git push".into(),
        subtitle: Some("Codex waiting".into()),
        thread_id: Some("thr-secret-1".into()),
        approval_id: Some("apr-42".into()),
        created_at: "2026-12-26T00:00:00Z".into(),
    };

    let env = encrypt_push_payload_with_nonce(&host_key, nonce, "apns-tok-123".into(), &payload).unwrap();
    // Verify ZERO plaintext leaks into opaque envelope
    let wire_json = serde_json::to_string(&env).unwrap();
    for secret in ["DevWorkstation", "Approve git push", "thr-secret-1", "apr-42", "Codex"] {
        assert!(!wire_json.contains(secret), "push wire payload leaked plaintext `{secret}`");
    }

    let decrypted = decrypt_push_payload(&dev_key, &env.ciphertext_blob).unwrap();
    assert_eq!(decrypted, payload);

    // Wrong key fails authentication
    let wrong_key = [0xFF; 32];
    assert_eq!(decrypt_push_payload(&wrong_key, &env.ciphertext_blob), Err(NoiseError::AuthFailed));

    let computed = PushCryptoGoldenVector {
        salt: std::str::from_utf8(PUSH_HKDF_SALT).unwrap().to_owned(),
        aad: std::str::from_utf8(PUSH_AAD).unwrap().to_owned(),
        device_id: device_id.to_owned(),
        host_static_secret_b64url: host_kp.secret_key_b64url().to_string(),
        host_static_pub_b64url: host_kp.public_key_b64url(),
        device_static_secret_b64url: dev_kp.secret_key_b64url().to_string(),
        device_static_pub_b64url: dev_kp.public_key_b64url(),
        nonce_b64url: b64(&nonce),
        derived_push_key_b64url: b64(host_key.as_ref()),
        payload,
        ciphertext_blob: env.ciphertext_blob,
    };

    let path = vectors_dir().join("push_crypto_golden.json");
    if std::env::var("AKMUX_UPDATE_VECTORS").as_deref() == Ok("1") {
        std::fs::write(&path, serde_json::to_string_pretty(&computed).unwrap() + "\n").unwrap();
    }
    let expected: PushCryptoGoldenVector = serde_json::from_str(&std::fs::read_to_string(&path).expect("push_crypto_golden.json")).unwrap();
    assert_eq!(computed, expected);
}

#[test]
fn x25519_rejects_low_order_non_contributory_public_keys()
{
    let kp = StaticKeypair::from_secret_bytes([0x11; 32]);
    let zero_point = [0u8; 32];
    let mut one_point = [0u8; 32];
    one_point[0] = 1;

    assert!(matches!(kp.diffie_hellman(&zero_point), Err(NoiseError::InvalidKey(_))));
    assert!(matches!(kp.diffie_hellman(&one_point), Err(NoiseError::InvalidKey(_))));
    assert!(matches!(NoiseIkInitiator::initiate(kp.clone(), zero_point, b"hi"), Err(NoiseError::InvalidKey(_))));
    assert!(matches!(derive_push_encryption_key(&kp, &zero_point, "dev-1"), Err(NoiseError::InvalidKey(_))));
}
