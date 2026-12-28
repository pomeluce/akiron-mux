use akmux_config::core::catalog::{CodexCatalog, CodexModel, ReasoningEffortLevel, TruncationPolicy};
use akmux_config::core::model::{AntigravityProfile, CodexProfile, PiModel, PiProfile, Profile, ProfileMode, SyncState, ToolId, WireProtocol as ConfigWireProtocol};
use akmux_protocol::*;

pub(super) fn map_config_err(err: akmux_config::Error) -> RpcError
{
    use akmux_config::Error as E;
    match err {
        E::ExternalConflict { details, .. } => RpcError::new(RpcErrorCode::Conflict, details).with_diagnostic(DiagnosticCode::ExternalManagedConflict),
        E::CorruptNativeFile { reason, .. } => RpcError::new(RpcErrorCode::Conflict, reason).with_diagnostic(DiagnosticCode::CorruptNativeFile),
        E::CredentialStoreUnavailable(msg) | E::SecretBackupUnavailable(msg) => {
            RpcError::new(RpcErrorCode::VaultLocked, msg).with_diagnostic(DiagnosticCode::CredentialStoreUnavailable)
        }
        E::Unsupported { reason, .. } => RpcError::new(RpcErrorCode::Unsupported, reason),
        E::ProfileNotFound(m) | E::TargetNotFound(m) => RpcError::new(RpcErrorCode::NotFound, m),
        E::InvalidConfig(m) => RpcError::new(RpcErrorCode::InvalidRequest, m),
        other => RpcError::new(RpcErrorCode::Internal, akmux_config::core::redaction::redact_text(&other.to_string())),
    }
}

pub(super) fn sync_to_dto(sync: &SyncState) -> ProviderSyncStateDto
{
    match sync {
        SyncState::InSync => ProviderSyncStateDto::InSync,
        SyncState::OutOfSync { details } | SyncState::ExternalUnmanagedChange { details } => ProviderSyncStateDto::OutOfSync { details: details.clone() },
        SyncState::NeverApplied => ProviderSyncStateDto::NeverApplied,
        SyncState::ExternalManagedConflict { details } => ProviderSyncStateDto::ExternalManagedConflict { details: details.clone() },
        SyncState::NativeMissing { details } => ProviderSyncStateDto::NativeMissing { details: details.clone() },
        SyncState::Corrupt { details } => ProviderSyncStateDto::Corrupt { details: details.clone() },
        SyncState::NotInstalled => ProviderSyncStateDto::NotInstalled,
        SyncState::Unsupported { details } => ProviderSyncStateDto::Unsupported { details: details.clone() },
        SyncState::NeedsAttention { details } => ProviderSyncStateDto::NeedsAttention { details: details.clone() },
    }
}

pub(super) fn profile_to_dto(p: &Profile, has_saved_secret: bool) -> ProviderProfileDto
{
    ProviderProfileDto {
        id: p.id.clone(),
        name: p.name.clone(),
        mode: match p.mode {
            ProfileMode::Official => ProviderMode::Official,
            ProfileMode::ThirdParty => ProviderMode::ThirdParty,
        },
        has_saved_secret,
        codex: p.codex.as_ref().map(|c| CodexProfileDto {
            base_url: c.base_url.clone(),
            catalog: c.catalog.as_ref().map(|cat| CodexCatalogDto {
                models: cat
                    .models
                    .iter()
                    .map(|m| CodexModelDto {
                        slug: m.slug.clone(),
                        display_name: Some(m.display_name.clone()),
                        description: Some(m.description.clone()),
                        context_window: Some(m.context_window),
                        max_context_window: m.max_context_window,
                        effective_context_window_percent: Some(m.effective_context_window_percent),
                        default_reasoning_level: Some(m.default_reasoning_effort.clone()),
                        supported_reasoning_levels: m
                            .supported_reasoning_efforts
                            .iter()
                            .map(|l| CodexReasoningEffortDto {
                                effort: l.effort.clone(),
                                description: l.description.clone(),
                            })
                            .collect(),
                        input_modalities: m.input_modalities.clone(),
                        truncation_mode: Some(m.truncation_policy.mode.clone()),
                        truncation_limit: Some(m.truncation_policy.limit),
                        supports_parallel_tool_calls: Some(m.supports_parallel_tool_calls),
                        support_verbosity: Some(m.support_verbosity),
                        default_verbosity: m.default_verbosity.clone(),
                        supports_search_tool: Some(m.supports_search_tool),
                        is_default: m.is_default,
                    })
                    .collect(),
            }),
        }),
        antigravity: p.antigravity.as_ref().map(|a| AntigravityProfileDto {
            url: a.url.clone(),
            wire_protocol: match a.wire_protocol {
                ConfigWireProtocol::Genai => WireProtocol::Genai,
                ConfigWireProtocol::Openai => WireProtocol::Openai,
            },
        }),
        pi: p.pi.as_ref().map(|pi| PiProfileDto {
            provider_id: pi.provider_id.clone(),
            base_url: pi.base_url.clone(),
            api: pi.api.clone(),
            models: pi
                .models
                .iter()
                .map(|m| PiModelDto {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    api: m.api.clone(),
                    reasoning: m.reasoning,
                    context_window: m.context_window,
                    max_tokens: m.max_tokens,
                })
                .collect(),
        }),
        updated_at: p.updated_at.clone(),
    }
}

pub(super) fn dto_to_profile(dto: ProviderProfileDto, target_id: &str, tool: ToolId) -> Profile
{
    let id = if dto.id.trim().is_empty() { akmux_config::core::service::new_id() } else { dto.id };
    let mode = match dto.mode {
        ProviderMode::Official => ProfileMode::Official,
        ProviderMode::ThirdParty => ProfileMode::ThirdParty,
    };
    Profile {
        id: id.clone(),
        name: dto.name,
        mode,
        credential_ref: if mode == ProfileMode::ThirdParty {
            Some(akmux_config::core::model::credential_ref(target_id, tool, &id))
        } else {
            None
        },
        antigravity: dto.antigravity.map(|a| AntigravityProfile {
            url: a.url,
            wire_protocol: match a.wire_protocol {
                WireProtocol::Genai => ConfigWireProtocol::Genai,
                WireProtocol::Openai => ConfigWireProtocol::Openai,
            },
            extra: Default::default(),
        }),
        codex: dto.codex.map(|c| CodexProfile {
            base_url: c.base_url,
            catalog: c.catalog.map(|cat| CodexCatalog {
                models: cat
                    .models
                    .into_iter()
                    .map(|m| CodexModel {
                        slug: m.slug.clone(),
                        display_name: m.display_name.unwrap_or_else(|| m.slug.clone()),
                        description: m.description.unwrap_or_default(),
                        context_window: m.context_window.unwrap_or(128_000),
                        max_context_window: m.max_context_window,
                        effective_context_window_percent: m.effective_context_window_percent.unwrap_or(95),
                        default_reasoning_effort: m.default_reasoning_level.unwrap_or_else(|| "medium".into()),
                        supported_reasoning_efforts: m
                            .supported_reasoning_levels
                            .into_iter()
                            .map(|l| ReasoningEffortLevel {
                                effort: l.effort,
                                description: l.description,
                            })
                            .collect(),
                        input_modalities: if m.input_modalities.is_empty() { vec!["text".into()] } else { m.input_modalities },
                        supports_parallel_tool_calls: m.supports_parallel_tool_calls.unwrap_or(true),
                        support_verbosity: m.support_verbosity.unwrap_or(false),
                        default_verbosity: m.default_verbosity,
                        supports_search_tool: m.supports_search_tool.unwrap_or(false),
                        truncation_policy: TruncationPolicy {
                            mode: m.truncation_mode.unwrap_or_else(|| "tokens".into()),
                            limit: m.truncation_limit.unwrap_or(10_000),
                        },
                        is_default: m.is_default,
                        extra: Default::default(),
                    })
                    .collect(),
                extra: Default::default(),
            }),
            extra: Default::default(),
        }),
        pi: dto.pi.map(|pi| PiProfile {
            provider_id: pi.provider_id,
            base_url: pi.base_url,
            api: pi.api,
            models: pi
                .models
                .into_iter()
                .map(|m| PiModel {
                    id: m.id,
                    name: m.name,
                    api: m.api,
                    reasoning: m.reasoning,
                    context_window: m.context_window,
                    max_tokens: m.max_tokens,
                })
                .collect(),
            extra: Default::default(),
        }),
        created_at: None,
        updated_at: None,
        extra: Default::default(),
    }
}
