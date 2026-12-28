//! Unit tests for browser security policy, profile isolation, capacity/TTL reclamation, proxy safety, and CDP keys.

use std::time::Duration;

use akmux_protocol::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::browser_runtime::{build_cdp_key_events, http_get_loopback};

#[test]
fn browser_security_policy_enforces_strict_origin_and_blocks_flag_injection()
{
    let policy = BrowserSecurityPolicy {
        unattended: true,
        allow_eval: false,
        permission_mode: BrowserAgentPermissionMode::Allowlist,
        allowed_origins: vec!["https://preview.local.test:8443".into()],
    };
    assert!(policy.check_navigation_allowed("about:blank").is_ok());
    assert!(policy.check_navigation_allowed("http://localhost:5173/app").is_ok());
    assert!(policy.check_navigation_allowed("http://127.0.0.1:3000/login").is_ok());
    assert!(policy.check_navigation_allowed("https://preview.local.test:8443/dashboard").is_ok());
    // Different scheme or port on same host MUST be blocked!
    assert!(matches!(
        policy.check_navigation_allowed("http://preview.local.test:8443/dashboard"),
        Err(BrowserError::OriginBlocked(_))
    ));
    assert!(matches!(
        policy.check_navigation_allowed("https://preview.local.test:9999/dashboard"),
        Err(BrowserError::OriginBlocked(_))
    ));
    // CLI flag injection & dangerous schemes MUST be blocked!
    assert!(matches!(validate_browser_url("--gpu-launcher=evil"), Err(BrowserError::OriginBlocked(_))));
    assert!(matches!(policy.check_navigation_allowed("file:///etc/passwd"), Err(BrowserError::OriginBlocked(_))));
    assert!(matches!(policy.check_navigation_allowed("javascript:alert(1)"), Err(BrowserError::OriginBlocked(_))));
}

#[tokio::test]
async fn browser_manager_enforces_profile_isolation_capacity_ttl_and_safe_loopback_proxy()
{
    let dir = tempfile::tempdir().unwrap();
    let mgr = BrowserManager::new_headless_stub(dir.path().join("profiles"), 2, Duration::from_millis(25));

    // Rejects dangerous URL at open_session seam
    assert!(mgr.open_session("bad", Some("--evil-flag".into()), None, None, None).await.is_err());

    let s1 = mgr.open_session("proj-a-wt-1", Some("http://127.0.0.1:3000".into()), None, None, None).await.unwrap();
    let s2 = mgr.open_session("proj-b-wt-2", Some("http://127.0.0.1:4000".into()), None, None, None).await.unwrap();
    assert_ne!(mgr.profile_dir_for_scope(&s1.scope_id).unwrap(), mgr.profile_dir_for_scope(&s2.scope_id).unwrap());
    assert_eq!(mgr.list_sessions().len(), 2);

    mgr.set_agent_controlled(&s1.session_id, true).unwrap();
    mgr.set_agent_controlled(&s2.session_id, true).unwrap();
    assert!(matches!(mgr.open_session("proj-c", None, None, None, None).await, Err(BrowserError::CapacityExceeded(2))));

    mgr.set_agent_controlled(&s1.session_id, false).unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert_eq!(mgr.reclaim_idle_sessions(), 1);
    assert!(mgr.profile_dir_for_scope(&s1.scope_id).unwrap().exists());

    // Internal port block prevents tunneling to MCP/CDP ports
    mgr.register_internal_port(49999);
    assert!(matches!(mgr.open_local_proxy(&s2.session_id, 49999).await, Err(BrowserError::OriginBlocked(_))));

    let target_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target_port = target_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = target_listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                if let Ok(n) = sock.read(&mut buf).await {
                    if n > 0 {
                        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello").await;
                    }
                }
            });
        }
    });

    let discovered = BrowserManager::discover_listening_ports(Some(target_port));
    assert!(discovered.contains(&target_port));

    let proxy_url = mgr.open_local_proxy(&s2.session_id, target_port).await.unwrap();
    assert!(proxy_url.starts_with("http://127.0.0.1:"));
    let parsed = url::Url::parse(&proxy_url).unwrap();
    let body = http_get_loopback(parsed.port().unwrap(), "/").await.unwrap();
    assert_eq!(body, "hello");

    // P0-3: resolve_input_url strictly rejects dangerous schemes (never rewrites into Google search)
    assert!(mgr.resolve_input_url("javascript:alert(1)").is_err());
    assert!(mgr.resolve_input_url("file:///etc/passwd").is_err());
    assert!(mgr.resolve_input_url("chrome://settings").is_err());

    // P0-2: validate_chromium_executable_path & validate_extension_dir
    let fake_sh = dir.path().join("sh");
    std::fs::write(&fake_sh, "#!/bin/sh\n").unwrap();
    assert!(validate_chromium_executable_path(&fake_sh.to_string_lossy()).is_err());
    let fake_chromium = dir.path().join("chromium");
    std::fs::write(&fake_chromium, "#!/bin/sh\n").unwrap();
    assert!(validate_chromium_executable_path(&fake_chromium.to_string_lossy()).is_ok());

    let bad_ext = dir.path().join("ext,inject");
    std::fs::create_dir_all(&bad_ext).unwrap();
    std::fs::write(bad_ext.join("manifest.json"), "{}").unwrap();
    assert!(validate_extension_dir(&bad_ext.to_string_lossy()).is_err());
    let no_manifest = dir.path().join("ext-empty");
    std::fs::create_dir_all(&no_manifest).unwrap();
    assert!(validate_extension_dir(&no_manifest.to_string_lossy()).is_err());
    let good_ext = dir.path().join("ext-ok");
    std::fs::create_dir_all(&good_ext).unwrap();
    std::fs::write(good_ext.join("manifest.json"), r#"{"manifest_version":3}"#).unwrap();
    assert!(validate_extension_dir(&good_ext.to_string_lossy()).is_ok());

    mgr.close_session(&s2.session_id).unwrap();

    // Strict proxy rule injection guard & BrowserAgentPermissionMode enforcement
    assert!(validate_browser_proxy_url("http://127.0.0.1:7890"));
    assert!(validate_browser_proxy_url("socks5h://127.0.0.1:1080"));
    assert!(!validate_browser_proxy_url("http://127.0.0.1:8080;https=http://evil:80"));
    assert!(!validate_browser_proxy_url("http://"));
    assert!(!validate_browser_proxy_url("http://127.0.0.1:8080/path?x=1"));

    let local_only = BrowserSecurityPolicy {
        unattended: false,
        allow_eval: false,
        permission_mode: BrowserAgentPermissionMode::LocalhostOnly,
        allowed_origins: vec!["https://preview.local.test".into()],
    };
    assert!(local_only.check_navigation_allowed("http://127.0.0.1:5173").is_ok());
    assert!(local_only.check_navigation_allowed("https://preview.local.test").is_err());

    let allowlist = BrowserSecurityPolicy {
        permission_mode: BrowserAgentPermissionMode::Allowlist,
        ..local_only.clone()
    };
    assert!(allowlist.check_navigation_allowed("https://preview.local.test/app").is_ok());
    assert!(allowlist.check_navigation_allowed("https://example.com").is_err());

    let ask_every = BrowserSecurityPolicy {
        permission_mode: BrowserAgentPermissionMode::AskEveryTime,
        ..local_only
    };
    assert!(ask_every.check_navigation_allowed("http://127.0.0.1:5173").is_err());

    // #6: CDP key dispatch MUST never serialize `"text": null`
    let enter_evs = build_cdp_key_events("Enter", None);
    assert_eq!(enter_evs.len(), 3);
    assert_eq!(enter_evs[0]["type"], "rawKeyDown");
    assert!(enter_evs[0].get("text").is_none());
    assert_eq!(enter_evs[1]["type"], "char");
    assert_eq!(enter_evs[1]["text"], "\r");
    assert_eq!(enter_evs[2]["type"], "keyUp");
    assert!(enter_evs[2].get("text").is_none());

    let bs_evs = build_cdp_key_events("Backspace", None);
    assert_eq!(bs_evs.len(), 2);
    assert!(bs_evs.iter().all(|v| v.get("text").is_none()));
    assert_eq!(bs_evs[0]["windowsVirtualKeyCode"], 8);

    let space_evs = build_cdp_key_events(" ", Some(" "));
    assert_eq!(space_evs[0]["text"], " ");
    assert!(space_evs[1].get("text").is_none());
}
