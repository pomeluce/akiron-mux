use std::os::unix::net::UnixListener;
use std::sync::{mpsc, Arc};
use std::time::Duration;

use akmux_protocol::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use super::framed_rpc::FramedRpcConnection;
use super::*;

#[test]
fn local_ipc_persistent_connection_delivers_live_events_and_catches_up_since_seq()
{
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("akmuxd.sock");
    let listener = UnixListener::bind(&sock).unwrap();

    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let host_info = HostInfo {
            host_id: "local-test".into(),
            display_name: "Test IPC Host".into(),
            kind: HostKind::Local,
            status: HostStatus::Online,
            transport: TransportMode::LocalIpc,
            os: "linux".into(),
            arch: "x86_64".into(),
            home_dir: "/tmp".into(),
            general_root_dir: "/tmp/s".into(),
            daemon_version: "3.0.0".into(),
            protocol_version: PROTOCOL_VERSION,
            distribution: None,
            latency_ms: Some(0),
            status_reason: None,
            enabled_agents: AgentKind::ALL.to_vec(),
            registered_agents: AgentDescriptor::builtin_all(),
        };

        let frame1 = read_frame_sync(&mut stream).unwrap();
        let req1: RpcRequestEnvelope = serde_json::from_slice(&frame1.payload).unwrap();
        let resp1 = RpcResponseEnvelope {
            protocol_version: PROTOCOL_VERSION,
            id: req1.id,
            result: Some(RpcResponse::HostInfo(Box::new(host_info))),
            error: None,
        };
        write_frame_sync(&mut stream, &BridgeFrame::control(serde_json::to_vec(&resp1).unwrap())).unwrap();

        let frame2 = read_frame_sync(&mut stream).unwrap();
        let req2: RpcRequestEnvelope = serde_json::from_slice(&frame2.payload).unwrap();
        let resp2 = RpcResponseEnvelope {
            protocol_version: PROTOCOL_VERSION,
            id: req2.id,
            result: Some(RpcResponse::Pong {
                server_time: "2026-12-25T16:00:00Z".into(),
            }),
            error: None,
        };
        write_frame_sync(&mut stream, &BridgeFrame::control(serde_json::to_vec(&resp2).unwrap())).unwrap();

        std::thread::sleep(Duration::from_millis(20));
        let live_ev = RpcEventEnvelope {
            event_seq: 1,
            host_id: "local-test".into(),
            timestamp: "2026-12-25T16:00:01Z".into(),
            event: RpcEvent::TimelineTextDelta {
                thread_id: "thr-1".into(),
                turn_id: "turn-1".into(),
                item_id: "m-1".into(),
                is_reasoning: false,
                delta: "streamed-after-rpc".into(),
            },
        };
        write_frame_sync(&mut stream, &BridgeFrame::event(serde_json::to_vec(&live_ev).unwrap())).unwrap();

        let frame3 = read_frame_sync(&mut stream).unwrap();
        let req3: RpcRequestEnvelope = serde_json::from_slice(&frame3.payload).unwrap();
        let resp3 = RpcResponseEnvelope {
            protocol_version: PROTOCOL_VERSION,
            id: req3.id,
            result: Some(RpcResponse::EventSubscription {
                current_seq: 2,
                missed_events: vec![RpcEventEnvelope {
                    event_seq: 2,
                    host_id: "local-test".into(),
                    timestamp: "2026-12-25T16:00:02Z".into(),
                    event: RpcEvent::AttentionChanged {
                        thread_id: "thr-1".into(),
                        attention: AttentionState::Completion,
                    },
                }],
                snapshot_required: false,
            }),
            error: None,
        };
        write_frame_sync(&mut stream, &BridgeFrame::control(serde_json::to_vec(&resp3).unwrap())).unwrap();
    });

    let adapter = LocalIpcHostAdapter::connect(&sock).unwrap();
    assert_eq!(adapter.host_info().host_id, "local-test");

    let pong = adapter.call(RpcRequest::HostPing).unwrap();
    assert!(matches!(pong, RpcResponse::Pong { .. }));

    let mut received = Vec::new();
    for _ in 0..200 {
        received.extend(adapter.drain_events());
        if !received.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].event_seq, 1);

    let (cur_seq, missed, snap_req) = adapter.catch_up_events(1).unwrap();
    assert_eq!(cur_seq, 2);
    assert!(!snap_req);
    assert_eq!(missed.len(), 1);
    assert_eq!(missed[0].event_seq, 2);

    server.join().unwrap();
}

#[test]
fn ssh_bridge_args_reuse_ssh_config_and_invoke_bridge_stdio()
{
    let args = build_ssh_bridge_args("gpu-box", None);
    assert!(args.contains(&"-T".to_owned()));
    assert!(args.contains(&"ConnectTimeout=10".to_owned()));
    assert!(args.contains(&"--".to_owned()));
    assert!(args.contains(&"gpu-box".to_owned()));
    assert!(args.ends_with(&["--".to_owned(), "gpu-box".to_owned(), "akmuxd".to_owned(), "bridge-stdio".to_owned()]));
    let custom = build_ssh_bridge_args("dev", Some("/opt/bin/akmuxd"));
    assert!(custom.ends_with(&["/opt/bin/akmuxd".to_owned(), "bridge-stdio".to_owned()]));
    assert!(SshTunnelHostAdapter::connect("-oProxyCommand=id", None).is_err());
    assert!(SshTunnelHostAdapter::connect("host with space", None).is_err());
}

#[test]
fn stdio_bridge_handshake_times_out_and_kills_stalled_child()
{
    let info = HostInfo {
        host_id: "ssh:stall".into(),
        display_name: "stall".into(),
        kind: HostKind::Remote,
        status: HostStatus::Connecting,
        transport: TransportMode::SshTunnel,
        os: "linux".into(),
        arch: String::new(),
        home_dir: String::new(),
        general_root_dir: String::new(),
        daemon_version: String::new(),
        protocol_version: 0,
        distribution: None,
        latency_ms: None,
        status_reason: None,
        enabled_agents: Vec::new(),
        registered_agents: Vec::new(),
    };
    let started = std::time::Instant::now();
    // Append `; true` so shells like bash cannot `exec`-optimize `sleep`, ensuring a real
    // forked grandchild holds stdout/stderr pipes open (matching Ubuntu dash / ssh ProxyCommand).
    let err = match StdioBridgeHostAdapter::spawn_with_timeout("sh", &["-c".into(), "sleep 5; true".into()], info, Duration::from_millis(120)) {
        Ok(_) => panic!("stalled bridge should time out"),
        Err(err) => err,
    };
    assert_eq!(err.code, RpcErrorCode::Timeout);
    assert!(err.message.contains("timed out"), "unexpected error: {}", err.message);
    assert!(started.elapsed() < Duration::from_secs(3));
}

fn spawn_mock_e2ee_responder(host_kp: StaticKeypair, host_id: &'static str) -> (std::net::SocketAddr, std::thread::JoinHandle<()>)
{
    let (addr_tx, addr_rx) = mpsc::sync_channel(1);
    let handle = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let _ = addr_tx.send(addr);

            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let msg1 = match ws.next().await.unwrap().unwrap() {
                Message::Binary(b) => b,
                _ => panic!("expected msg1"),
            };
            let (responder, _) = NoiseIkResponder::read_message1(host_kp, &msg1).unwrap();
            let ack = NoiseServerAckPayload {
                host_id: host_id.into(),
                protocol_version: PROTOCOL_VERSION,
                accepted: true,
                reason: None,
            };
            let (mut transport, msg2) = responder.write_message2(&serde_json::to_vec(&ack).unwrap()).unwrap();
            ws.send(Message::Binary(msg2)).await.unwrap();

            for _ in 0..2 {
                let Some(Ok(Message::Binary(ct))) = ws.next().await else { break };
                let plain = transport.decrypt(&ct).unwrap();
                let (bf, _) = BridgeFrame::decode(&plain).unwrap();
                let req: RpcRequestEnvelope = serde_json::from_slice(&bf.payload).unwrap();
                let result = match req.request {
                    RpcRequest::HostGetInfo => RpcResponse::HostInfo(Box::new(HostInfo {
                        host_id: host_id.into(),
                        display_name: "Remote E2EE Mock".into(),
                        kind: HostKind::Remote,
                        status: HostStatus::Online,
                        transport: TransportMode::DirectE2ee,
                        os: "linux".into(),
                        arch: "x86_64".into(),
                        home_dir: "/home/dev".into(),
                        general_root_dir: "/home/dev/s".into(),
                        daemon_version: "3.0.0".into(),
                        protocol_version: PROTOCOL_VERSION,
                        distribution: None,
                        latency_ms: Some(1),
                        status_reason: None,
                        enabled_agents: AgentKind::ALL.to_vec(),
                        registered_agents: AgentDescriptor::builtin_all(),
                    })),
                    RpcRequest::HostPing => RpcResponse::Pong {
                        server_time: "2026-12-26T00:00:00Z".into(),
                    },
                    _ => RpcResponse::Ok,
                };
                let resp = RpcResponseEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    id: req.id,
                    result: Some(result),
                    error: None,
                };
                let resp_frame = BridgeFrame::control(serde_json::to_vec(&resp).unwrap()).encode().unwrap();
                let out_ct = transport.encrypt(&resp_frame).unwrap();
                ws.send(Message::Binary(out_ct)).await.unwrap();
            }
        });
    });
    let addr = addr_rx.recv().unwrap();
    (addr, handle)
}

#[test]
fn direct_first_and_relay_fallback_adapters_establish_noise_ik_e2ee()
{
    let host_kp = StaticKeypair::generate().unwrap();
    let (direct_addr, srv1) = spawn_mock_e2ee_responder(host_kp.clone(), "remote-direct");
    let client_kp = StaticKeypair::generate().unwrap();
    let direct_adapter = DirectOrRelayE2eeHostAdapter::connect(E2eeRemoteConnectConfig {
        host_id: "remote-direct".into(),
        host_static_pubkey_b64url: host_kp.public_key_b64url(),
        direct_endpoints: vec![format!("ws://{direct_addr}")],
        relay_url: Some("ws://127.0.0.1:1".into()),
        device_id: "desk-1".into(),
        device_name: "Desktop".into(),
        local_static: client_kp.clone(),
        pairing_token: Some("tok-1".into()),
        direct_probe_timeout: Duration::from_secs(2),
    })
    .unwrap();
    assert_eq!(direct_adapter.host_info().transport, TransportMode::DirectE2ee);
    assert!(matches!(direct_adapter.call(RpcRequest::HostPing).unwrap(), RpcResponse::Pong { .. }));
    drop(direct_adapter);
    srv1.join().unwrap();

    let host_kp2 = StaticKeypair::generate().unwrap();
    let (relay_addr, srv2) = spawn_mock_e2ee_responder(host_kp2.clone(), "remote-fallback");
    let fallback_adapter = DirectOrRelayE2eeHostAdapter::connect(E2eeRemoteConnectConfig {
        host_id: "remote-fallback".into(),
        host_static_pubkey_b64url: host_kp2.public_key_b64url(),
        direct_endpoints: vec!["ws://127.0.0.1:1".into()],
        relay_url: Some(format!("ws://{relay_addr}")),
        device_id: "desk-1".into(),
        device_name: "Desktop".into(),
        local_static: client_kp,
        pairing_token: Some("tok-2".into()),
        direct_probe_timeout: Duration::from_millis(250),
    })
    .unwrap();
    assert_eq!(fallback_adapter.host_info().transport, TransportMode::E2eeRelay);
    assert!(matches!(fallback_adapter.call(RpcRequest::HostPing).unwrap(), RpcResponse::Pong { .. }));
    drop(fallback_adapter);
    srv2.join().unwrap();
}

#[test]
fn framed_rpc_connection_does_not_hang_when_legacy_daemon_replies_with_id_zero_error()
{
    use std::os::unix::net::UnixStream;

    let (client_sock, mut server_sock) = UnixStream::pair().unwrap();
    let reader = client_sock.try_clone().unwrap();
    let conn = Arc::new(FramedRpcConnection::new(reader, client_sock));

    let (release_tx, release_rx) = mpsc::sync_channel::<()>(1);
    let srv = std::thread::spawn(move || {
        let _req = read_frame_sync(&mut server_sock).unwrap();
        let legacy_err = RpcResponseEnvelope {
            protocol_version: PROTOCOL_VERSION,
            id: RpcId::Number(0),
            result: None,
            error: Some(RpcError::new(RpcErrorCode::InvalidRequest, "unknown variant `get_host_workspace_settings`")),
        };
        let payload = serde_json::to_vec(&legacy_err).unwrap();
        write_frame_sync(&mut server_sock, &BridgeFrame::control(payload)).unwrap();
        // Keep the socket open until the client finishes failing fast so EOF cannot mask a hang.
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
    });

    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let conn_bg = conn.clone();
    std::thread::spawn(move || {
        let _ = done_tx.send(conn_bg.call(RpcRequest::GetHostWorkspaceSettings));
    });

    let outcome = done_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("client hung waiting for legacy id=0 error response instead of failing fast");
    let _ = release_tx.send(());
    let err = outcome.unwrap_err();
    assert_eq!(err.code, RpcErrorCode::InvalidRequest);
    srv.join().unwrap();
}
