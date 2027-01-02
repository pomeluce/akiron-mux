use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use akmux_config::core::config::ConfigStore;
use akmux_config::core::credentials::{encode_key, random_key, HostVaultCredentialStore};
use akmux_daemon::engine::DaemonEngine;
use akmux_daemon::history::NativeHistoryRoots;
use akmux_daemon::providers::ProviderManager;
use akmux_daemon::transport;
use akmux_protocol::*;

#[cfg(unix)]
#[tokio::test]
async fn unix_ipc_enforces_0600_permissions_and_serves_concurrent_clients()
{
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let sock_dir = dir.path().join("ipc");
    let sock_path = sock_dir.join("akmuxd.sock");
    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join(".codex"),
            agy_home: dir.path().join(".agy"),
            pi_home: dir.path().join(".pi/agent"),
        },
        None,
        HashMap::new(),
    );

    let server_sock = sock_path.clone();
    let server_eng = engine.clone();
    let server_task = tokio::spawn(async move {
        let _ = transport::serve_unix_ipc(&server_sock, server_eng).await;
    });

    // Wait for socket bind AND chmod 0600 (eliminates bind-then-chmod TOCTOU race under CI load).
    for _ in 0..250 {
        if let Ok(meta) = std::fs::metadata(&sock_path) {
            if (meta.permissions().mode() & 0o777) == 0o600 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(sock_path.exists());
    assert_eq!(std::fs::metadata(&sock_dir).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(std::fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777, 0o600);

    // Connect two concurrent clients and verify both get valid RPC responses
    let mut handles = Vec::new();
    for i in 0..2 {
        let sp = sock_path.clone();
        handles.push(tokio::spawn(async move {
            let mut stream = tokio::net::UnixStream::connect(&sp).await.unwrap();
            let req = RpcRequestEnvelope {
                protocol_version: PROTOCOL_VERSION,
                id: RpcId::Number(i + 1),
                request: RpcRequest::HostPing,
            };
            transport::write_frame(&mut stream, &BridgeFrame::control(serde_json::to_vec(&req).unwrap())).await.unwrap();
            let resp_frame = transport::read_frame(&mut stream).await.unwrap().unwrap();
            let resp: RpcResponseEnvelope = serde_json::from_slice(&resp_frame.payload).unwrap();
            assert!(resp.error.is_none());
            assert!(matches!(resp.result, Some(RpcResponse::Pong { .. })));
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    server_task.abort();
}

#[tokio::test]
async fn provider_rpc_with_host_vault_enforces_fail_closed_and_unlock_flow()
{
    let dir = tempfile::tempdir().unwrap();
    let cfg_dir = dir.path().join("config");
    let vault = HostVaultCredentialStore::new(cfg_dir.join("vault.enc"));
    let pm = Arc::new(
        ProviderManager::with_backends(
            "local".into(),
            cfg_dir.clone(),
            ConfigStore::new(&cfg_dir),
            Arc::new(vault.clone()),
            Some(vault),
            HostVaultMode::HostVault,
        )
        .unwrap(),
    );

    let engine = DaemonEngine::with_drivers_for_test(
        "local",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join(".codex"),
            agy_home: dir.path().join(".agy"),
            pi_home: dir.path().join(".pi/agent"),
        },
        Some(pm),
        HashMap::new(),
    );

    // Locked initially -> saving a secret must fail closed with VaultLocked
    let status = match engine.handle_rpc(RpcRequest::GetHostVaultStatus).await.unwrap() {
        RpcResponse::HostVaultStatus(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(!status.unlocked);

    let save_err = engine
        .handle_rpc(RpcRequest::SaveProviderProfile(Box::new(SaveProviderProfileParams {
            agent: AgentKind::Codex,
            profile: ProviderProfileDto {
                id: "p1".into(),
                name: "Custom Codex".into(),
                mode: ProviderMode::ThirdParty,
                has_saved_secret: false,
                codex: Some(CodexProfileDto {
                    base_url: "https://provider.example/v1".into(),
                    catalog: None,
                }),
                antigravity: None,
                pi: None,
                updated_at: None,
            },
            secret: Some(TransientSecretPayload { value: "sk-vault-secret".into() }),
            make_active: true,
        })))
        .await
        .unwrap_err();
    assert_eq!(save_err.code, RpcErrorCode::VaultLocked);

    // Unlock vault -> saving secret succeeds
    let key_b64 = encode_key(&random_key().unwrap());
    let unlocked = match engine.handle_rpc(RpcRequest::UnlockHostVault { key_base64: key_b64.to_string() }).await.unwrap() {
        RpcResponse::HostVaultStatus(s) => s,
        other => panic!("unexpected: {other:?}"),
    };
    assert!(unlocked.unlocked);

    engine
        .handle_rpc(RpcRequest::SaveProviderProfile(Box::new(SaveProviderProfileParams {
            agent: AgentKind::Codex,
            profile: ProviderProfileDto {
                id: "p1".into(),
                name: "Custom Codex".into(),
                mode: ProviderMode::ThirdParty,
                has_saved_secret: false,
                codex: Some(CodexProfileDto {
                    base_url: "https://provider.example/v1".into(),
                    catalog: None,
                }),
                antigravity: None,
                pi: None,
                updated_at: None,
            },
            secret: Some(TransientSecretPayload { value: "sk-vault-secret".into() }),
            make_active: true,
        })))
        .await
        .unwrap();
}

#[test]
fn wsl_bridge_helpers_build_args_hash_script_and_backoff()
{
    let args = transport::build_wsl_bridge_args("Ubuntu-24.04", Some("alice"), "/home/alice/.local/share/akmux/bin/akmuxd");
    assert_eq!(
        args,
        vec!["-d", "Ubuntu-24.04", "-u", "alice", "--exec", "/home/alice/.local/share/akmux/bin/akmuxd", "bridge-stdio"]
    );
    let script = transport::wsl_hash_check_script("/home/alice/.local/share/akmux/bin/akmuxd", "deadbeef");
    assert!(script.contains("sha256sum") && script.contains("deadbeef"));
    assert_eq!(transport::wsl_reconnect_backoff_ms(1), 500);
    assert_eq!(transport::wsl_reconnect_backoff_ms(5), 10_000);
}

#[tokio::test]
async fn unknown_rpc_method_preserves_request_id_in_error_envelope()
{
    let dir = tempfile::tempdir().unwrap();
    let engine = DaemonEngine::with_drivers_for_test(
        "local-unknown-rpc",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home: dir.path().join("agy"),
            pi_home: dir.path().join("pi"),
        },
        None,
        HashMap::new(),
    );

    let (mut client_side, server_side) = tokio::io::duplex(4096);
    let srv = tokio::spawn(async move {
        let _ = transport::serve_framed_connection(server_side, engine).await;
    });

    let unknown_req = br#"{"protocol_version":1,"id":42,"request":{"method":"future_unknown_rpc_v99"}}"#.to_vec();
    transport::write_frame(&mut client_side, &BridgeFrame::control(unknown_req)).await.unwrap();

    let reply = tokio::time::timeout(Duration::from_secs(5), transport::read_frame(&mut client_side))
        .await
        .expect("timed out waiting for error reply")
        .unwrap()
        .expect("expected control frame");
    assert_eq!(reply.channel, FrameChannel::HighControl);
    let env: RpcResponseEnvelope = serde_json::from_slice(&reply.payload).unwrap();
    assert_eq!(env.id, RpcId::Number(42), "error response MUST echo caller's RpcId instead of 0");
    assert_eq!(env.error.as_ref().map(|e| e.code), Some(RpcErrorCode::InvalidRequest));

    drop(client_side);
    let _ = srv.await;
}

#[cfg(unix)]
#[tokio::test]
async fn bridge_stdio_proxies_transparently_to_running_unix_ipc_daemon()
{
    use tokio::io::AsyncReadExt;

    let dir = tempfile::tempdir().unwrap();
    let sock_path = dir.path().join("akmuxd.sock");
    let engine = DaemonEngine::with_drivers_for_test(
        "wsl-proxy-test",
        dir.path().join("sessions"),
        NativeHistoryRoots {
            codex_home: dir.path().join("codex"),
            agy_home: dir.path().join("agy"),
            pi_home: dir.path().join("pi"),
        },
        None,
        HashMap::new(),
    );
    let eng_shutdown = engine.clone();
    let sock_srv = sock_path.clone();
    let srv = tokio::spawn(async move {
        let _ = transport::serve_unix_ipc(&sock_srv, engine).await;
    });

    for _ in 0..200 {
        if sock_path.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(sock_path.exists(), "unix IPC socket was not created in time");

    let unix_stream = tokio::net::UnixStream::connect(&sock_path).await.unwrap();
    let (mut client_side, bridge_side) = tokio::io::duplex(8192);
    let (bridge_r, bridge_w) = tokio::io::split(bridge_side);
    let proxy = tokio::spawn(async move {
        let _ = transport::proxy_bridge_stream_to_unix_stream(bridge_r, bridge_w, unix_stream).await;
    });

    let mut magic = [0u8; 8];
    client_side.read_exact(&mut magic).await.unwrap();
    assert_eq!(&magic, BRIDGE_MAGIC);

    let req = serde_json::to_vec(&RpcRequestEnvelope {
        protocol_version: PROTOCOL_VERSION,
        id: RpcId::Number(7),
        request: RpcRequest::HostGetInfo,
    })
    .unwrap();
    transport::write_frame(&mut client_side, &BridgeFrame::control(req)).await.unwrap();
    let frame = tokio::time::timeout(Duration::from_secs(5), transport::read_frame(&mut client_side))
        .await
        .expect("timed out waiting for proxied HostGetInfo")
        .unwrap()
        .expect("expected control frame");
    let resp: RpcResponseEnvelope = serde_json::from_slice(&frame.payload).unwrap();
    assert_eq!(resp.id, RpcId::Number(7));
    assert!(matches!(resp.result, Some(RpcResponse::HostInfo(info)) if info.host_id == "wsl-proxy-test"));

    drop(client_side);
    eng_shutdown.request_shutdown();
    let _ = proxy.await;
    let _ = srv.await;
}
