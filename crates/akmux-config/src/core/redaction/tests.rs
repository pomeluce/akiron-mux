use super::*;
use std::path::Path;

#[test]
fn masks_json_keys_headers_and_prefixed_tokens()
{
    let text = r#"{"apiKey":"abcd1234","ANTHROPIC_AUTH_TOKEN":"token-value"}
Authorization: Bearer abc.def.ghi
API sk-1234567890abcdef
"#;
    let redacted = redact_text(text);
    assert!(!redacted.contains("abcd1234"));
    assert!(!redacted.contains("token-value"));
    assert!(!redacted.contains("abc.def.ghi"));
    assert!(!redacted.contains("sk-1234567890abcdef"));
    assert!(redacted.contains(MASK));
}

#[test]
fn masks_environment_assignments()
{
    let redacted = redact_text("AGY_LLM_GATEWAY_API_KEY=super-secret-value\n");
    assert!(!redacted.contains("super-secret-value"));
}

#[test]
fn redacts_home_and_user_segments_from_paths()
{
    let home = Path::new("/home/alice");
    assert_eq!(redact_path(Path::new("/home/alice/.codex/config.toml"), Some(home)), "~/.codex/config.toml");
    let windows = redact_path(Path::new(r"C:\Users\alice\.codex\config.toml"), None);
    assert!(!windows.contains("alice"));
}

#[test]
fn leaves_ordinary_text_alone()
{
    let text = "model_provider = \"akmux\"\ncontext_window = 128000\n";
    assert_eq!(redact_text(text), text);
}

#[test]
fn masks_google_keys_escaped_quotes_and_multiple_windows_users()
{
    let text = r#"{"apiKey":"abc\"def12345"} AIzaSyD1234567890abcdefghijk C:\Users\alice\a and C:\Users\bob\b"#;
    let redacted = redact_user_segments_in_text(&redact_text(text));
    assert!(!redacted.contains("def12345"));
    assert!(!redacted.contains("AIzaSyD"));
    assert!(!redacted.contains("alice"));
    assert!(!redacted.contains("bob"));
}

#[test]
fn trailing_user_prefixes_never_panic_and_redact_quoted_assignments()
{
    assert_eq!(redact_user_segments_in_text("/home/"), "/home/");
    assert_eq!(redact_user_segments_in_text("/Users/"), "/Users/");
    assert_eq!(redact_user_segments_in_text(r"C:\Users\"), r"C:\Users\");

    let quoted = r#"ANTHROPIC_API_KEY="my-short-secret" AGY_LLM_GATEWAY_API_KEY="gw-secret" x-api-key:headerval https://u:pw123@example.com/v1"#;
    let out = redact_text(quoted);
    assert!(!out.contains("my-short-secret"));
    assert!(!out.contains("gw-secret"));
    assert!(!out.contains("headerval"));
    assert!(!out.contains("pw123"));
}
