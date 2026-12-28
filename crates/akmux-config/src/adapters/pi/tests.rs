use super::*;
use crate::core::credentials::SecretString;
use crate::core::model::{PiModel, PiProfile, TargetKind, TargetStatus, ToolState};
use crate::targets::io::LocalTargetIo;

#[test]
fn pi_adapter_plans_and_verifies_third_party_and_official_modes_preserving_unmanaged_keys()
{
    let dir = tempfile::tempdir().unwrap();
    let pi_dir = dir.path().join(".pi/agent");
    std::fs::create_dir_all(&pi_dir).unwrap();
    std::fs::write(pi_dir.join("settings.json"), r#"{"theme":"dark","skills":["~/.agents/skills"]}"#).unwrap();

    let target = Target {
        id: "native:local".into(),
        kind: TargetKind::Native,
        display_name: "Local".into(),
        distribution: None,
        user: None,
        home: dir.path().to_string_lossy().into_owned(),
        os: Some("linux".into()),
        arch: Some("x86_64".into()),
        status: TargetStatus::Ready,
        status_reason: None,
        tools: Default::default(),
        detections: Default::default(),
        install_id: None,
        extra: Default::default(),
    };
    let paths = TargetPaths::new(&target);
    let io = LocalTargetIo;
    let native = PI_ADAPTER.read_native_state(&target, &paths, &io).unwrap();
    let external = PI_ADAPTER.parse_external_state(&target, &paths, &native).unwrap();

    let profile = Profile {
        id: "pi-custom".into(),
        name: "Custom Pi".into(),
        mode: ProfileMode::ThirdParty,
        credential_ref: Some("credential://native-local/pi/pi-custom".into()),
        antigravity: None,
        codex: None,
        pi: Some(PiProfile {
            provider_id: "akmux".into(),
            base_url: "https://gateway.example.com/v1".into(),
            api: "openai-responses".into(),
            models: vec![PiModel {
                id: "gpt-5.4".into(),
                name: Some("GPT 5.4".into()),
                api: None,
                reasoning: true,
                context_window: Some(200_000),
                max_tokens: Some(16_384),
            }],
            extra: Default::default(),
        }),
        created_at: None,
        updated_at: None,
        extra: Default::default(),
    };

    let ctx = PlanContext {
        target: &target,
        paths: &paths,
        tool_state: &ToolState::default(),
        native: &native,
        external: &external,
        secret: Some(SecretString::new("sk-pi-secret")),
        official_auth_restore: None,
    };
    let plan = PI_ADAPTER.plan(&ctx, &profile).unwrap();
    assert_eq!(plan.writes.len(), 3);
    for w in &plan.writes {
        io.write_atomic(&w.path.host, &w.contents.0, w.private).unwrap();
    }

    // Verify unmanaged settings (`theme`, `skills`) preserved!
    let settings_txt = std::fs::read_to_string(pi_dir.join("settings.json")).unwrap();
    assert!(settings_txt.contains("\"theme\": \"dark\""));
    assert!(settings_txt.contains("\"defaultProvider\": \"akmux\""));

    let verified_native = PI_ADAPTER.read_native_state(&target, &paths, &io).unwrap();
    let verification = PI_ADAPTER.verify(&target, &paths, &verified_native, &plan.expected).unwrap();
    assert!(verification.ok(), "mismatches: {:?}", verification.mismatches);

    // Regression test for H6: custom provider_id roundtrip to Official mode while official auth exists!
    std::fs::write(
        pi_dir.join("auth.json"),
        r#"{"anthropic":{"type":"api_key","key":"sk-ant-official"},"my-corp":{"type":"api_key","key":"sk-corp"}}"#,
    )
    .unwrap();
    let mut custom_prof = profile.clone();
    custom_prof.pi.as_mut().unwrap().provider_id = "my-corp".into();
    let native2 = PI_ADAPTER.read_native_state(&target, &paths, &io).unwrap();
    let ext2 = PI_ADAPTER.parse_external_state(&target, &paths, &native2).unwrap();
    let ctx2 = PlanContext {
        target: &target,
        paths: &paths,
        tool_state: &ToolState::default(),
        native: &native2,
        external: &ext2,
        secret: Some(SecretString::new("sk-corp")),
        official_auth_restore: None,
    };
    let plan2 = PI_ADAPTER.plan(&ctx2, &custom_prof).unwrap();
    for w in &plan2.writes {
        io.write_atomic(&w.path.host, &w.contents.0, w.private).unwrap();
    }
    let applied_state = ToolState {
        applied: Some(crate::core::model::AppliedState {
            profile_id: custom_prof.id.clone(),
            applied_at: Some("2026-12-26T00:00:00Z".into()),
            managed: plan2.expected.managed.clone(),
            fingerprints: plan2.expected.file_fingerprints.clone(),
            secret_presence: plan2.expected.secret_presence.clone(),
            secret_digests: plan2.expected.secret_digests.clone(),
            generated_files: Vec::new(),
            last_backup_id: None,
            official_auth_backup_id: None,
            extra: Default::default(),
        }),
        ..Default::default()
    };

    let official_prof = Profile {
        id: "pi-official".into(),
        name: "Pi Official".into(),
        mode: ProfileMode::Official,
        credential_ref: None,
        antigravity: None,
        codex: None,
        pi: None,
        created_at: None,
        updated_at: None,
        extra: Default::default(),
    };
    let native3 = PI_ADAPTER.read_native_state(&target, &paths, &io).unwrap();
    let ext3 = PI_ADAPTER.parse_external_state(&target, &paths, &native3).unwrap();
    let ctx3 = PlanContext {
        target: &target,
        paths: &paths,
        tool_state: &applied_state,
        native: &native3,
        external: &ext3,
        secret: None,
        official_auth_restore: None,
    };
    let plan3 = PI_ADAPTER.plan(&ctx3, &official_prof).unwrap();
    for w in &plan3.writes {
        io.write_atomic(&w.path.host, &w.contents.0, w.private).unwrap();
    }
    let verified_off = PI_ADAPTER.read_native_state(&target, &paths, &io).unwrap();
    let ver_off = PI_ADAPTER.verify(&target, &paths, &verified_off, &plan3.expected).unwrap();
    assert!(ver_off.ok(), "official verify failed with pre-existing anthropic auth: {:?}", ver_off.mismatches);
    let auth_after = std::fs::read_to_string(pi_dir.join("auth.json")).unwrap();
    assert!(auth_after.contains("anthropic"), "official auth must remain intact");
    assert!(!auth_after.contains("my-corp"), "managed provider auth must be removed");
}
