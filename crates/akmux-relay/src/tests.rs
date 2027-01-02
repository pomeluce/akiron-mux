use super::*;

#[tokio::test]
async fn blind_relay_forwards_opaque_binary_frames_and_rejects_duplicate_host_hijack()
{
    let hub = RelayHub::new();
    let (addr, server) = hub.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();

    let (mut host_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/host/devbox-1")).await.unwrap();
    let (mut client_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/client/devbox-1")).await.unwrap();

    // Duplicate `/host/devbox-1` hijack attempt MUST be closed cleanly without disrupting active host!
    let (mut attacker_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/host/devbox-1")).await.unwrap();
    let attacker_closed = tokio::time::timeout(Duration::from_secs(2), attacker_ws.next())
        .await
        .map(|opt| matches!(opt, None | Some(Ok(Message::Close(_))) | Some(Err(_))))
        .unwrap_or(false);
    assert!(attacker_closed, "duplicate host slot registration must be rejected");

    // Active legitimate host & client remain connected and continue forwarding!
    let payload = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x42];
    client_ws.send(Message::Binary(payload.clone())).await.unwrap();
    let received = tokio::time::timeout(Duration::from_secs(5), host_ws.next())
        .await
        .expect("host_ws timed out")
        .unwrap()
        .unwrap();
    assert_eq!(received.into_data(), payload);

    let reply = vec![0xCA, 0xFE, 0xBA, 0xBE];
    host_ws.send(Message::Binary(reply.clone())).await.unwrap();
    let client_got = tokio::time::timeout(Duration::from_secs(5), client_ws.next())
        .await
        .expect("client_ws timed out")
        .unwrap()
        .unwrap();
    assert_eq!(client_got.into_data(), reply);
    assert_eq!(hub.forwarded_frames(), 2);

    server.abort();
}

#[tokio::test]
async fn client_connecting_before_host_is_closed_immediately_without_blocking_later_host()
{
    let hub = RelayHub::new();
    let (addr, server) = hub.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();

    // Early client arriving before host registration MUST fail fast instead of silently dropping frames.
    let (mut early_client, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/client/devbox-early")).await.unwrap();
    let early_closed = tokio::time::timeout(Duration::from_secs(2), early_client.next())
        .await
        .map(|opt| matches!(opt, None | Some(Ok(Message::Close(_))) | Some(Err(_))))
        .unwrap_or(false);
    assert!(early_closed, "client connecting to an offline host slot must be closed immediately");

    // Host registers next and subsequent client connects & forwards cleanly.
    let (mut host_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/host/devbox-early")).await.unwrap();
    let (mut client_ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/client/devbox-early")).await.unwrap();
    let payload = vec![0x11, 0x22, 0x33];
    client_ws.send(Message::Binary(payload.clone())).await.unwrap();
    let received = tokio::time::timeout(Duration::from_secs(2), host_ws.next())
        .await
        .expect("host_ws timed out")
        .unwrap()
        .unwrap();
    assert_eq!(received.into_data(), payload);

    server.abort();
}

#[tokio::test]
async fn http_push_bridge_accepts_opaque_envelope_and_rejects_extra_plaintext_fields()
{
    let hub = RelayHub::new();
    let (addr, server) = hub.clone().serve("127.0.0.1:0".parse().unwrap()).await.unwrap();

    // Valid opaque push envelope -> 202 Accepted
    let body = r#"{"device_push_token":"apns-1","ciphertext_blob":"QUJDREVGRw"}"#;
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST /push HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).await.unwrap();
    assert!(resp.starts_with("HTTP/1.1 202 Accepted"), "unexpected push response: {resp}");
    assert_eq!(hub.drain_recorded_pushes().await.len(), 1);

    // Plaintext leakage attempt with extra `title` field -> 400 Bad Request
    let bad_body = r#"{"device_push_token":"apns-1","ciphertext_blob":"QUJD","title":"LEAKED"}"#;
    let mut s2 = TcpStream::connect(addr).await.unwrap();
    let bad_req = format!(
        "POST /push HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_body}",
        bad_body.len()
    );
    s2.write_all(bad_req.as_bytes()).await.unwrap();
    let mut bad_resp = String::new();
    s2.read_to_string(&mut bad_resp).await.unwrap();
    assert!(bad_resp.starts_with("HTTP/1.1 400"), "extra plaintext field must be rejected: {bad_resp}");
    assert!(bad_resp.contains("Content-Type: text/plain"), "text error should send text/plain: {bad_resp}");

    // Truncated body shorter than Content-Length -> 400 Bad Request (no partial parse)
    let mut s3 = TcpStream::connect(addr).await.unwrap();
    let trunc_req = "POST /push HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 500\r\n\r\n{\"device_push_token\":\"x\"}";
    s3.write_all(trunc_req.as_bytes()).await.unwrap();
    s3.shutdown().await.unwrap();
    let mut trunc_resp = String::new();
    s3.read_to_string(&mut trunc_resp).await.unwrap();
    assert!(trunc_resp.starts_with("HTTP/1.1 400"), "truncated body must be rejected: {trunc_resp}");

    // Invalid WebSocket route -> rejected during HTTP handshake with 400 Bad Request (`D7`).
    let bad_ws = tokio_tungstenite::connect_async(format!("ws://{addr}/invalid/route/here")).await;
    assert!(bad_ws.is_err(), "invalid route must be rejected at WS handshake");

    server.abort();
}
