use std::collections::HashSet;

use akmux_protocol::*;
use base64::Engine;

use super::*;
use crate::scheduler::{Clock, FakeClock};
use crate::storage::DaemonStorage;

#[test]
fn pairing_manager_is_single_use_respects_ttl_and_invalidates_previous_on_refresh()
{
    let clock = FakeClock::from_rfc3339("2026-12-26T00:00:00Z");
    let mgr = PairingManager::new();

    let mk_req = || PairingOfferRequest {
        host_id: "h1".into(),
        host_display_name: "DevBox".into(),
        host_static_pubkey: "PUB1".into(),
        direct_endpoints: vec!["127.0.0.1:48291".into()],
        relay_url: None,
        ttl_secs: Some(60),
    };

    let offer1 = mgr.create_offer(mk_req(), clock.now_utc()).unwrap();
    let offer2 = mgr.create_offer(mk_req(), clock.now_utc()).unwrap();

    // Refreshing QR immediately invalidates old token
    assert!(mgr.consume_token(&offer1.pairing_token, clock.now_utc()).is_err());

    // Valid token succeeds ONCE and replay fails
    assert!(mgr.consume_token(&offer2.pairing_token, clock.now_utc()).is_ok());
    assert!(mgr.consume_token(&offer2.pairing_token, clock.now_utc()).is_err());

    // Expired token rejected
    let offer3 = mgr.create_offer(mk_req(), clock.now_utc()).unwrap();
    clock.advance_secs(61);
    assert!(mgr.consume_token(&offer3.pairing_token, clock.now_utc()).is_err());
}

#[test]
fn push_notifier_enforces_quiet_hours_dedup_task_mute_and_zero_plaintext()
{
    let storage = DaemonStorage::open_in_memory().unwrap();
    let host_kp = StaticKeypair::generate().unwrap();
    let dev_kp = StaticKeypair::generate().unwrap();
    let push_key = derive_push_encryption_key(&host_kp, dev_kp.public_bytes(), "dev-iphone").unwrap();
    let push_key_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(*push_key);

    storage
        .register_authorized_device(
            &AuthorizedDeviceInfo {
                device_id: "dev-iphone".into(),
                device_name: "iPhone".into(),
                device_platform: "ios".into(),
                device_static_pubkey: dev_kp.public_key_b64url(),
                paired_at: "2026-12-26T00:00:00Z".into(),
                last_seen_at: Some("2026-12-26T00:00:00Z".into()),
                push_registered: false,
            },
            Some(&push_key_b64),
        )
        .unwrap();
    storage.update_device_push_token("dev-iphone", Some("apns-token-xyz")).unwrap();

    let clock = FakeClock::from_rfc3339("2026-12-26T10:00:00Z");
    let notifier = PushNotifier::new(PushRouterConfig {
        enabled: true,
        quiet_hours_utc: Some((22, 7)),
        muted_task_ids: HashSet::from(["task-muted".into()]),
        bridge_http_endpoint: None,
    });

    // Emits encrypted envelope containing ZERO plaintext
    let envs = notifier.notify(
        &storage,
        &clock,
        "host-1",
        "MySecretWorkstation",
        PushEventKind::InteractionAttention,
        "Approval: rm -rf /tmp/build".into(),
        Some("Codex needs permission".into()),
        Some("thr-secret-42".into()),
        Some("apr-9".into()),
        None,
    );
    assert_eq!(envs.len(), 1);
    assert_eq!(envs[0].device_push_token, "apns-token-xyz");
    assert!(!envs[0].ciphertext_blob.contains("MySecretWorkstation"));
    assert!(!envs[0].ciphertext_blob.contains("thr-secret-42"));
    assert!(!envs[0].ciphertext_blob.contains("Approval"));

    // Device decrypts with its own derived key
    let dev_side_key = derive_push_encryption_key(&dev_kp, host_kp.public_bytes(), "dev-iphone").unwrap();
    let plain = decrypt_push_payload(&dev_side_key, &envs[0].ciphertext_blob).unwrap();
    assert_eq!(plain.title, "Approval: rm -rf /tmp/build");
    assert_eq!(plain.thread_id.as_deref(), Some("thr-secret-42"));

    // Rapid duplicate within 5s is debounced
    let dup = notifier.notify(
        &storage,
        &clock,
        "host-1",
        "MySecretWorkstation",
        PushEventKind::InteractionAttention,
        "Approval: rm -rf /tmp/build".into(),
        None,
        Some("thr-secret-42".into()),
        Some("apr-9".into()),
        None,
    );
    assert!(dup.is_empty());

    // Muted task is suppressed
    clock.advance_secs(10);
    let muted = notifier.notify(
        &storage,
        &clock,
        "host-1",
        "MySecretWorkstation",
        PushEventKind::ScheduledRunCompleted,
        "Daily Report".into(),
        None,
        None,
        None,
        Some("task-muted"),
    );
    assert!(muted.is_empty());

    // Quiet hours (23:00 UTC) suppress pushes
    let night_clock = FakeClock::from_rfc3339("2026-12-26T23:30:00Z");
    let quiet = notifier.notify(
        &storage,
        &night_clock,
        "host-1",
        "MySecretWorkstation",
        PushEventKind::CompletionAttention,
        "Long build finished".into(),
        None,
        Some("thr-99".into()),
        None,
        None,
    );
    assert!(quiet.is_empty());
}
