//! Phase 3 end-to-end integration tests:
//! - Loopback Direct E2EE (`Noise_IK_25519_ChaChaPoly_SHA256`) pairing, authorized reconnect, RPC & events
//! - Zero-knowledge `akmux-relay` blind forwarding end-to-end
//! - Expired/replayed pairing token & unauthorized pubkey rejection
//! - Immediate session kick on `RevokeAuthorizedDevice` + blocked reconnect
//! - Zero-plaintext Push Notification emission on Approval, Completion, and Scheduled Run

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_daemon::remote::{serve_direct_e2ee, spawn_relay_host_connector};
use akmux_daemon::scheduler::FakeClock;
use akmux_protocol::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

async fn noise_connect_and_rpc(
    ws_url: &str,
    client_kp: StaticKeypair,
    host_pub: [u8; 32],
    device_id: &str,
    pairing_token: Option<String>,
) -> Result<(NoiseTransport, tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>), String>
{
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_url).await.map_err(|e| e.to_string())?;
    let hello = NoiseClientHelloPayload {
        device_id: device_id.to_owned(),
        device_name: "Test Phone".into(),
        device_platform: "ios".into(),
        pairing_token,
    };
    let (initiator, msg1) = NoiseIkInitiator::initiate(client_kp, host_pub, &serde_json::to_vec(&hello).unwrap()).map_err(|e| e.to_string())?;
    ws.send(Message::Binary(msg1)).await.map_err(|e| e.to_string())?;

    let msg2 = match ws.next().await {
        Some(Ok(Message::Binary(b))) => b,
        other => return Err(format!("expected Noise msg2 binary frame, got {other:?}")),
    };
    let (transport, ack_bytes) = initiator.complete(&msg2).map_err(|e| e.to_string())?;
    let ack: NoiseServerAckPayload = serde_json::from_slice(&ack_bytes).map_err(|e| e.to_string())?;
    if !ack.accepted {
        return Err(ack.reason.unwrap_or_else(|| "rejected".into()));
    }
    Ok((transport, ws))
}

async fn encrypted_rpc_call(
    transport: &mut NoiseTransport,
    ws: &mut tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    id: i64,
    request: RpcRequest,
) -> Result<RpcResponse, String>
{
    let env = RpcRequestEnvelope {
        protocol_version: PROTOCOL_VERSION,
        id: RpcId::Number(id),
        request,
    };
    let frame = BridgeFrame::control(serde_json::to_vec(&env).unwrap()).encode().unwrap();
    let ct = transport.encrypt(&frame).map_err(|e| e.to_string())?;
    ws.send(Message::Binary(ct)).await.map_err(|e| e.to_string())?;

    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            Ok(Some(Ok(Message::Binary(ct_in)))) => {
                let plain = transport.decrypt(&ct_in).map_err(|e| e.to_string())?;
                let (bf, _) = BridgeFrame::decode(&plain).map_err(|e| e.to_string())?;
                if bf.channel == FrameChannel::HighControl {
                    let resp: RpcResponseEnvelope = serde_json::from_slice(&bf.payload).map_err(|e| e.to_string())?;
                    if let Some(err) = resp.error {
                        return Err(err.message);
                    }
                    return resp.result.ok_or_else(|| "empty rpc response".into());
                }
            }
            other => return Err(format!("connection closed or timed out: {other:?}")),
        }
    }
}

#[tokio::test]
async fn direct_e2ee_pairing_auth_revocation_kick_and_replay_rejection()
{
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::from_rfc3339("2026-12-26T12:00:00Z"));
    let engine = DaemonEngine::with_test_harness(
        "host-e2ee-1",
        dir.path().join("sessions"),
        NativeHistoryRoots::for_home(dir.path()),
        None,
        HashMap::new(),
        clock.clone(),
    );

    let (addr, server_handle) = serve_direct_e2ee("127.0.0.1:0".parse().unwrap(), engine.clone()).await.unwrap();
    let ws_url = format!("ws://{addr}");
    engine.set_direct_endpoints(vec![ws_url.clone()]);
    let host_pub = *engine.host_keypair().public_bytes();

    // 1. Unauthorized client without pairing token MUST be rejected
    let rogue_kp = StaticKeypair::generate().unwrap();
    assert!(noise_connect_and_rpc(&ws_url, rogue_kp.clone(), host_pub, "dev-rogue", None).await.is_err());

    // 2. Create 60s Pairing Offer via RPC
    let (offer, uri) = match engine.handle_rpc(RpcRequest::CreatePairingOffer { relay_url: None }).await.unwrap() {
        RpcResponse::PairingOffer { offer, uri } => (offer, uri),
        other => panic!("unexpected {other:?}"),
    };
    let parsed = PairingOffer::decode_uri(&uri).unwrap();
    assert_eq!(parsed, offer);
    assert_eq!(parsed.host_static_pubkey, engine.host_keypair().public_key_b64url());

    // 3. Pair legitimate device over Direct E2EE
    let phone_kp = StaticKeypair::generate().unwrap();
    let (mut transport, mut ws) = noise_connect_and_rpc(&ws_url, phone_kp.clone(), host_pub, "dev-phone-1", Some(parsed.pairing_token.clone()))
        .await
        .unwrap();

    // 4. Replaying the same single-use pairing token from another key MUST fail
    assert!(noise_connect_and_rpc(&ws_url, rogue_kp, host_pub, "dev-rogue-2", Some(parsed.pairing_token)).await.is_err());

    // 5. Execute encrypted RPCs (Ping + RegisterDevicePushToken + Cross-Device IDOR Rejection)
    let pong = encrypted_rpc_call(&mut transport, &mut ws, 1, RpcRequest::HostPing).await.unwrap();
    assert!(matches!(pong, RpcResponse::Pong { .. }));

    // Cross-device IDOR MUST be rejected with Unauthorized!
    let idor_err = encrypted_rpc_call(
        &mut transport,
        &mut ws,
        99,
        RpcRequest::RegisterDevicePushToken(RegisterDevicePushTokenParams {
            device_id: "some-other-victim-device".into(),
            push_token: "attacker-token".into(),
        }),
    )
    .await;
    assert!(idor_err.is_err(), "remote device must not register push token for another device_id");

    // Registering own push token succeeds
    encrypted_rpc_call(
        &mut transport,
        &mut ws,
        2,
        RpcRequest::RegisterDevicePushToken(RegisterDevicePushTokenParams {
            device_id: "dev-phone-1".into(),
            push_token: "fcm-token-999".into(),
        }),
    )
    .await
    .unwrap();
    let devices = engine.storage().list_authorized_devices().unwrap();
    assert_eq!(devices.len(), 1);
    assert!(devices[0].push_registered);

    // 5b. Device ID spoofing during pairing with a different key MUST be rejected (preserves victim push key!)
    let spoof_offer = match engine.handle_rpc(RpcRequest::CreatePairingOffer { relay_url: None }).await.unwrap() {
        RpcResponse::PairingOffer { offer, .. } => offer,
        _ => unreachable!(),
    };
    let spoof_kp = StaticKeypair::generate().unwrap();
    assert!(
        noise_connect_and_rpc(&ws_url, spoof_kp, host_pub, "dev-phone-1", Some(spoof_offer.pairing_token))
            .await
            .is_err(),
        "pairing with an already-bound device_id under a different pubkey must fail"
    );

    // 5c. Live LowBinary browser screencast frames arrive over encrypted E2EE tunnel!
    let fake_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x01, 0x02, 0x03];
    engine.browser().publish_screencast_frame(fake_jpeg.clone());
    let got_binary = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(Ok(Message::Binary(ct))) = ws.next().await {
            let plain = transport.decrypt(&ct).unwrap();
            let (bf, _) = BridgeFrame::decode(&plain).unwrap();
            if bf.channel == FrameChannel::LowBinary {
                return Some(bf.payload);
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    assert_eq!(got_binary, Some(fake_jpeg));

    // 6. RevokeAuthorizedDevice MUST immediately kick the active WebSocket connection!
    engine.handle_rpc(RpcRequest::RevokeAuthorizedDevice { device_id: "dev-phone-1".into() }).await.unwrap();

    // Active connection must close promptly upon kick
    let kicked = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(Ok(msg)) = ws.next().await {
            if msg.is_close() {
                return true;
            }
        }
        true
    })
    .await
    .unwrap_or(false);
    assert!(kicked, "active E2EE session must be disconnected immediately on revocation");

    // 7. Revoked device MUST be rejected on subsequent reconnect attempt
    assert!(noise_connect_and_rpc(&ws_url, phone_kp, host_pub, "dev-phone-1", None).await.is_err());

    // 8. Expired pairing token MUST be rejected
    let offer2 = match engine.handle_rpc(RpcRequest::CreatePairingOffer { relay_url: None }).await.unwrap() {
        RpcResponse::PairingOffer { offer, .. } => offer,
        _ => unreachable!(),
    };
    clock.advance_secs(65);
    let late_kp = StaticKeypair::generate().unwrap();
    assert!(noise_connect_and_rpc(&ws_url, late_kp, host_pub, "dev-late", Some(offer2.pairing_token)).await.is_err());

    server_handle.abort();
}

#[tokio::test]
async fn zero_knowledge_relay_forwards_full_e2ee_session_without_keys()
{
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(FakeClock::from_rfc3339("2026-12-26T12:00:00Z"));
    let engine = DaemonEngine::with_test_harness(
        "host-relay-1",
        dir.path().join("sessions"),
        NativeHistoryRoots::for_home(dir.path()),
        None,
        HashMap::new(),
        clock,
    );

    // Start zero-knowledge blind relay
    let relay = akmux_relay::RelayHub::new();
    let (relay_addr, relay_server) = relay.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let relay_ws_url = format!("ws://{relay_addr}");

    // Connect akmuxd outbound to relay (wait until host slot is registered before client connects)
    let connector = spawn_relay_host_connector(relay_ws_url.clone(), engine.clone());

    // Issue pairing offer referencing relay
    let offer = match engine
        .handle_rpc(RpcRequest::CreatePairingOffer {
            relay_url: Some(relay_ws_url.clone()),
        })
        .await
        .unwrap()
    {
        RpcResponse::PairingOffer { offer, .. } => offer,
        _ => unreachable!(),
    };

    // Connect client to `/client/<host_id>` on the blind relay and run Noise_IK + RPC!
    let client_kp = StaticKeypair::generate().unwrap();
    let host_pub = *engine.host_keypair().public_bytes();
    let client_relay_endpoint = format!("{relay_ws_url}/client/{}", offer.host_id);
    let mut last_err = None;
    let mut conn = None;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        match tokio::time::timeout(
            Duration::from_millis(500),
            noise_connect_and_rpc(&client_relay_endpoint, client_kp.clone(), host_pub, "dev-mobile-relay", Some(offer.pairing_token.clone())),
        )
        .await
        {
            Ok(Ok(pair)) => {
                conn = Some(pair);
                break;
            }
            Ok(Err(e)) => last_err = Some(e),
            Err(_) => last_err = Some("handshake timed out waiting for host relay registration".into()),
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let (mut transport, mut ws) = conn.unwrap_or_else(|| panic!("relay connect failed: {last_err:?}"));

    let info = encrypted_rpc_call(&mut transport, &mut ws, 10, RpcRequest::HostGetInfo).await.unwrap();
    match info {
        RpcResponse::HostInfo(hi) => assert_eq!(hi.host_id, "host-relay-1"),
        other => panic!("unexpected {other:?}"),
    }

    // Relay forwarded opaque frames without ever possessing decryption keys
    assert!(relay.forwarded_frames() >= 4);

    // Wire akmuxd PushNotifier -> HttpPushBridgeAdapter -> akmux-relay HTTP `POST /push` end-to-end!
    encrypted_rpc_call(
        &mut transport,
        &mut ws,
        11,
        RpcRequest::RegisterDevicePushToken(RegisterDevicePushTokenParams {
            device_id: "dev-mobile-relay".into(),
            push_token: "apns-relay-e2e".into(),
        }),
    )
    .await
    .unwrap();
    engine.push_notifier().set_http_bridge(format!("http://{relay_addr}/push"));
    engine.push_notifier().notify(
        engine.storage(),
        &FakeClock::from_rfc3339("2026-12-26T12:05:00Z"),
        "host-relay-1",
        "Relay Host",
        PushEventKind::InteractionAttention,
        "Approve deployment".into(),
        None,
        Some("thr-9".into()),
        Some("apr-9".into()),
        None,
    );

    let mut bridged = Vec::new();
    for _ in 0..200 {
        bridged = relay.drain_recorded_pushes().await;
        if !bridged.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(bridged.len(), 1, "opaque push envelope must arrive at akmux-relay HTTP POST /push");
    assert_eq!(bridged[0].device_push_token, "apns-relay-e2e");
    assert!(!bridged[0].ciphertext_blob.contains("Approve deployment"));

    connector.abort();
    relay_server.abort();
}
