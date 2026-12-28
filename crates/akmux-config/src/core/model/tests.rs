use super::*;

#[test]
fn slug_rejects_dots_and_avoids_empty_collisions()
{
    assert_ne!(slug(".."), "..");
    assert_ne!(slug("."), ".");
    assert_eq!(slug("native:local"), "native-local");
    assert_eq!(slug("wsl:Ubuntu"), "wsl-Ubuntu");
    assert_ne!(slug("配置一"), slug("配置二"));
}

#[test]
fn validate_url_rejects_controls_credentials_and_redacts_errors()
{
    assert!(validate_url("https://api.example.com/v1", true).is_ok());
    assert!(validate_url("https://api.example.com\r\nINJECT=1", true).is_err());
    assert!(validate_url(" https://api.example.com", true).is_err());
    assert!(validate_url("https://user:pass@api.example.com", true).is_err());
    assert!(validate_url("http://api.example.com", true).is_err());
    assert!(validate_url("http://api.example.com", false).is_ok());
    let err = validate_url("not-a-url-sk-secretkey1234567890", false).unwrap_err().to_string();
    assert!(!err.contains("sk-secretkey1234567890"));
}

#[test]
fn validate_credential_ref_checks_three_segments()
{
    assert!(validate_credential_ref("credential://wsl-Ubuntu/codex/prof-1").is_ok());
    assert!(validate_credential_ref("credential://target/wsl-Ubuntu/codex/prof-1").is_err());
    assert!(validate_credential_ref("credential://wsl-Ubuntu/codex/").is_err());
}

#[test]
fn is_windows_native_respects_explicit_target_os()
{
    let base = Target {
        id: "t".to_owned(),
        kind: TargetKind::Native,
        display_name: "t".to_owned(),
        distribution: None,
        user: None,
        home: "/home/dev".to_owned(),
        os: Some("linux".to_owned()),
        arch: None,
        status: TargetStatus::Ready,
        status_reason: None,
        tools: Default::default(),
        detections: Default::default(),
        install_id: None,
        extra: Default::default(),
    };
    assert!(!base.is_windows_native());

    let mut win_native = base.clone();
    win_native.os = Some("windows".to_owned());
    assert!(win_native.is_windows_native());

    let mut wsl_win = win_native;
    wsl_win.kind = TargetKind::Wsl;
    assert!(!wsl_win.is_windows_native());
}

#[test]
fn target_deserialization_skips_legacy_claude_code_detection()
{
    let raw = serde_json::json!({
        "schema_version": 1,
        "targets": [{
            "id": "native:local",
            "kind": "native",
            "display_name": "Local",
            "home": "/home/dev",
            "tools": {
                "antigravity": {},
                "codex": {},
                "claude_code": { "profiles": [] }
            },
            "detections": {
                "antigravity": { "tool": "antigravity", "installed": true },
                "claude_code": { "tool": "claude_code", "installed": true },
                "codex": { "tool": "codex", "installed": true }
            }
        }]
    });
    let cfg: AppConfig = serde_json::from_value(raw).expect("legacy claude_code entries must not break config load");
    assert_eq!(cfg.targets.len(), 1);
    assert!(cfg.targets[0].detection(ToolId::Codex).is_some());
    assert!(cfg.targets[0].detection(ToolId::Antigravity).is_some());
    assert_eq!(cfg.targets[0].detections.len(), 2);
}
