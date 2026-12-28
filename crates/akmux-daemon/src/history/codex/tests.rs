use super::*;

#[test]
fn extracts_latest_codex_context_usage_from_rollout_jsonl()
{
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("rollout.jsonl");
    let lines = [
        r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1200,"output_tokens":300,"cached_input_tokens":400,"total_tokens":1500},"model_context_window":200000}}}"#,
        r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":9500,"output_tokens":500,"cached_input_tokens":2000,"total_tokens":10000},"model_context_window":258400}}}"#,
    ]
    .join("\n");
    std::fs::write(&p, lines).unwrap();

    let usage = extract_codex_context_usage(&p).expect("usage parsed");
    assert_eq!(usage.used_tokens, 10_000);
    assert_eq!(usage.context_window, Some(258_400));
    assert_eq!(usage.input_tokens, Some(9_500));
    assert_eq!(usage.output_tokens, Some(500));
    assert_eq!(usage.cached_tokens, Some(2_000));
    assert!(!usage.estimated);
}

#[test]
fn codex_rollout_resets_stale_full_usage_after_compaction()
{
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("rollout-compact.jsonl");
    let lines = [
        r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":245000,"output_tokens":5000,"total_tokens":250000},"model_context_window":258400}}}"#,
        r#"{"type":"compacted","payload":{"message":"Short compacted summary"}}"#,
    ]
    .join("\n");
    std::fs::write(&p, lines).unwrap();

    let usage = extract_codex_context_usage(&p).expect("usage parsed");
    assert!(usage.used_tokens < 1_000, "post-compaction usage must reset from 250K, got {}", usage.used_tokens);
    assert_eq!(usage.context_window, Some(258_400));
    assert!(usage.estimated);

    let bundle = parse_codex_rollout_bundle(&p).expect("bundle parsed");
    let b_usage = bundle.context_usage.expect("bundle usage");
    assert!(b_usage.used_tokens < 1_000);
    assert_eq!(b_usage.context_window, Some(258_400));
}
