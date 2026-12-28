#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use akmux_config::core::apply::ApplyOptions;
use akmux_config::core::catalog::{CodexCatalog, CodexModel, ReasoningEffortLevel, TruncationPolicy};
use akmux_config::core::command::{CommandOutput, CommandRunner, CommandSpec};
use akmux_config::core::config::ConfigStore;
use akmux_config::core::credentials::MemoryCredentialStore;
use akmux_config::core::model::{AntigravityProfile, AppConfig, CapabilityState, CodexProfile, ProfileMode, Target, TargetKind, TargetStatus, ToolDetection, ToolId, WireProtocol};
use akmux_config::core::service::{blank_profile, AkmuxService};
use akmux_config::targets::io::{MemoryTargetIo, TargetIo};
use akmux_config::targets::paths::TargetPaths;

#[derive(Debug)]
pub struct SuccessRunner;

impl CommandRunner for SuccessRunner
{
    fn run(&self, _spec: &CommandSpec) -> Result<CommandOutput, akmux_config::core::command::CommandError>
    {
        Ok(CommandOutput {
            status: Some(0),
            stdout: String::new(),
            stdout_bytes: Vec::new(),
            stderr: String::new(),
            stderr_bytes: Vec::new(),
            truncated: false,
        })
    }
}

pub struct Harness
{
    pub _dir: tempfile::TempDir,
    pub service: AkmuxService,
    pub io: Arc<MemoryTargetIo>,
    pub config: AppConfig,
    pub target: Target,
}

impl Harness
{
    pub fn new(tool_version: &str) -> Self
    {
        Self::with_kind(TargetKind::Native, tool_version)
    }

    pub fn with_kind(kind: TargetKind, tool_version: &str) -> Self
    {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let config_root = dir.path().join("config");
        let target = test_target(&home, kind, tool_version);
        let mut config = AppConfig::default();
        config.targets.push(target.clone());
        let io = Arc::new(MemoryTargetIo::new());
        let credentials = Arc::new(MemoryCredentialStore::new());
        let service = AkmuxService::new(ConfigStore::new(config_root), credentials, io.clone(), Arc::new(SuccessRunner));
        Self {
            _dir: dir,
            service,
            io,
            config,
            target,
        }
    }

    pub fn paths(&self) -> TargetPaths
    {
        TargetPaths::new(&self.target)
    }

    pub fn read(&self, path: &Path) -> String
    {
        String::from_utf8(self.io.read(path).unwrap().unwrap()).unwrap()
    }

    pub fn write(&self, path: &Path, contents: &str)
    {
        self.io.write_atomic(path, contents.as_bytes(), true).unwrap();
    }

    pub fn add_profile(&mut self, tool: ToolId, name: &str, mode: ProfileMode, setup: impl FnOnce(&mut akmux_config::core::model::Profile)) -> String
    {
        let mut profile = blank_profile(tool, name, mode);
        setup(&mut profile);
        let profile = self.service.save_profile(&mut self.config, &self.target.id, tool, profile, true).unwrap();
        profile.id
    }

    pub fn set_secret(&self, tool: ToolId, profile_id: &str, secret: &str)
    {
        self.service.set_secret(&self.config, &self.target.id, tool, profile_id, secret).unwrap();
    }

    pub fn apply(&mut self, tool: ToolId, profile_id: &str, options: ApplyOptions) -> akmux_config::core::apply::ApplyOutcome
    {
        self.service.apply_profile(&mut self.config, &self.target.id, tool, profile_id, options).unwrap()
    }

    pub fn status(&self, tool: ToolId) -> akmux_config::core::service::ToolStatus
    {
        self.service.status(&self.config, &self.target.id, tool).unwrap()
    }
}

pub fn test_target(home: &Path, kind: TargetKind, version: &str) -> Target
{
    let mut detections = BTreeMap::new();
    for tool in ToolId::ALL {
        detections.insert(
            tool.key().to_owned(),
            ToolDetection {
                tool,
                installed: true,
                version: Some(version.to_owned()),
                executable: Some(format!("/usr/bin/{}", tool.key())),
                below_minimum: false,
                minimum_version: None,
                capability: CapabilityState::Supported,
                reason: None,
                config_paths: Vec::new(),
                warnings: Vec::new(),
                probe_notes: Vec::new(),
                checked_at: None,
                extra: Default::default(),
            },
        );
    }
    Target {
        id: "native:local".to_owned(),
        kind,
        display_name: "Test target".to_owned(),
        distribution: if kind == TargetKind::Wsl { Some("Ubuntu".to_owned()) } else { None },
        user: Some("dev".to_owned()),
        home: home.to_string_lossy().into_owned(),
        os: Some("linux".to_owned()),
        arch: Some("x86_64".to_owned()),
        status: TargetStatus::Ready,
        status_reason: None,
        tools: Default::default(),
        detections,
        install_id: None,
        extra: Default::default(),
    }
}

pub fn antigravity_profile(url: &str, wire: WireProtocol) -> impl FnOnce(&mut akmux_config::core::model::Profile) + '_
{
    move |profile| {
        profile.antigravity = Some(AntigravityProfile {
            url: url.to_owned(),
            wire_protocol: wire,
            extra: Default::default(),
        });
    }
}

pub fn codex_profile(base_url: &str, catalog: Option<CodexCatalog>) -> impl FnOnce(&mut akmux_config::core::model::Profile) + '_
{
    move |profile| {
        profile.codex = Some(CodexProfile {
            base_url: base_url.to_owned(),
            catalog,
            extra: Default::default(),
        });
    }
}

pub fn catalog() -> CodexCatalog
{
    CodexCatalog {
        models: vec![
            CodexModel {
                slug: "custom-model".to_owned(),
                display_name: "Custom Model".to_owned(),
                description: "test".to_owned(),
                context_window: 128000,
                max_context_window: Some(200000),
                effective_context_window_percent: 90,
                default_reasoning_effort: "medium".to_owned(),
                supported_reasoning_efforts: vec![
                    ReasoningEffortLevel::with_default_description("low"),
                    ReasoningEffortLevel::with_default_description("medium"),
                ],
                input_modalities: vec!["text".to_owned(), "image".to_owned()],
                supports_parallel_tool_calls: true,
                support_verbosity: true,
                default_verbosity: Some("medium".to_owned()),
                supports_search_tool: true,
                truncation_policy: TruncationPolicy::default(),
                is_default: true,
                extra: Default::default(),
            },
            CodexModel {
                slug: "second-model".to_owned(),
                display_name: "Second Model".to_owned(),
                description: String::new(),
                context_window: 32000,
                max_context_window: None,
                effective_context_window_percent: 100,
                default_reasoning_effort: "low".to_owned(),
                supported_reasoning_efforts: vec![ReasoningEffortLevel::with_default_description("low")],
                input_modalities: vec!["text".to_owned()],
                supports_parallel_tool_calls: false,
                support_verbosity: false,
                default_verbosity: None,
                supports_search_tool: false,
                truncation_policy: TruncationPolicy::default(),
                is_default: false,
                extra: Default::default(),
            },
        ],
        extra: Default::default(),
    }
}
