//! Provider Workbench editor state synchronization, Codex model input flush/load, and profile persistence (`#16`, `#19`).

use akmux_protocol::*;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::ui::AkironMuxApp;

pub(in crate::ui) const SAVED_KEY_MASK: &str = "••••••••••••";

/// All 6 Codex reasoning effort tiers + persistent mode selectable as clickable buttons (`#1`, `#16`).
pub(in crate::ui) const CODEX_EFFORT_OPTIONS: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

pub(in crate::ui) fn default_codex_model(slug: &str, is_default: bool) -> CodexModelDto
{
    CodexModelDto {
        slug: slug.to_owned(),
        display_name: Some(slug.to_owned()),
        description: Some(String::new()),
        context_window: Some(272_000),
        max_context_window: None,
        effective_context_window_percent: Some(95),
        default_reasoning_level: Some("high".into()),
        supported_reasoning_levels: vec![
            CodexReasoningEffortDto {
                effort: "low".into(),
                description: "Low".into(),
            },
            CodexReasoningEffortDto {
                effort: "medium".into(),
                description: "Medium".into(),
            },
            CodexReasoningEffortDto {
                effort: "high".into(),
                description: "High".into(),
            },
            CodexReasoningEffortDto {
                effort: "xhigh".into(),
                description: "XHigh".into(),
            },
        ],
        input_modalities: vec!["text".into(), "image".into()],
        truncation_mode: Some("tokens".into()),
        truncation_limit: Some(10_000),
        supports_parallel_tool_calls: Some(true),
        support_verbosity: Some(false),
        default_verbosity: None,
        supports_search_tool: Some(false),
        is_default,
    }
}

impl AkironMuxApp
{
    pub(crate) fn sync_provider_workbench_editor(&mut self, agent: AgentKind, window: &mut Window, cx: &mut Context<Self>)
    {
        // Never overwrite an active "+ New Profile" draft on re-render (`#16`).
        if self.provider_ui.creating_new {
            return;
        }
        let Some(snap) = self.state.provider_snapshots.iter().find(|s| s.agent == agent).cloned() else {
            return;
        };
        let target_id = self
            .provider_ui
            .selected_profile_id
            .clone()
            .filter(|id| snap.profiles.iter().any(|p| &p.id == id))
            .or_else(|| snap.active_profile_id.clone().filter(|id| snap.profiles.iter().any(|p| &p.id == id)))
            .or_else(|| snap.profiles.first().map(|p| p.id.clone()));

        let load_key = format!("{}:{}:{}", self.state.settings_provider_host_id, agent.key(), target_id.as_deref().unwrap_or("new"));
        if self.provider_ui.editor_loaded_key == load_key {
            return;
        }
        self.provider_ui.editor_loaded_key = load_key;
        self.provider_ui.selected_profile_id = target_id.clone();

        if let Some(prof) = target_id.as_deref().and_then(|id| snap.profiles.iter().find(|p| p.id == id)) {
            self.load_profile_into_workbench_inputs(prof, window, cx);
        } else {
            self.start_new_profile_in_workbench(agent, window, cx);
        }
    }

    pub(in crate::ui) fn start_new_profile_in_workbench(&mut self, agent: AgentKind, window: &mut Window, cx: &mut Context<Self>)
    {
        self.provider_ui.creating_new = true;
        self.provider_ui.selected_profile_id = None;
        self.provider_ui.editor_loaded_key = format!("{}:{}:new", self.state.settings_provider_host_id, agent.key());
        self.provider_ui.editor_mode = ProviderMode::ThirdParty;
        self.provider_ui.editor_wire = WireProtocol::Genai;
        self.provider_ui.editor_has_saved_secret = false;
        self.provider_ui.name_input.update(cx, |i, cx| {
            i.set_value("", window, cx);
            i.focus(window, cx);
        });
        self.provider_ui.url_input.update(cx, |i, cx| i.set_value("", window, cx));
        self.provider_ui.secret_input.update(cx, |i, cx| {
            i.set_placeholder("sk-...", window, cx);
            i.set_value("", window, cx);
        });
        self.provider_ui.pi_provider_id_input.update(cx, |i, cx| i.set_value("custom", window, cx));
        self.provider_ui.pi_api_input.update(cx, |i, cx| i.set_value("openai-responses", window, cx));
        self.provider_ui.codex_models = Vec::new();
        self.provider_ui.codex_selected_model = 0;
        self.provider_ui.pi_models = Vec::new();
        self.provider_ui.models_json_input.update(cx, |i, cx| i.set_value("[]", window, cx));
        self.load_selected_codex_model_inputs(window, cx);
    }

    pub(in crate::ui) fn load_profile_into_workbench_inputs(&mut self, prof: &ProviderProfileDto, window: &mut Window, cx: &mut Context<Self>)
    {
        self.provider_ui.creating_new = false;
        self.provider_ui.selected_profile_id = Some(prof.id.clone());
        self.provider_ui.editor_mode = prof.mode;
        self.provider_ui.editor_wire = prof.antigravity.as_ref().map(|a| a.wire_protocol).unwrap_or(WireProtocol::Genai);
        self.provider_ui.editor_has_saved_secret = prof.has_saved_secret;
        self.provider_ui.name_input.update(cx, |i, cx| i.set_value(prof.name.clone(), window, cx));

        let url = prof
            .codex
            .as_ref()
            .map(|c| c.base_url.clone())
            .or_else(|| prof.antigravity.as_ref().map(|a| a.url.clone()))
            .or_else(|| prof.pi.as_ref().map(|pi| pi.base_url.clone()))
            .unwrap_or_default();
        self.provider_ui.url_input.update(cx, |i, cx| i.set_value(url, window, cx));
        // Keep the secret input empty when a key is already saved in OS Keyring / Host Vault
        // so typing a new key can never concatenate onto literal mask bullets (`P1-3`).
        let secret_ph = if prof.has_saved_secret {
            match self.state.language {
                Language::ZhCn => "••••••••••••（已安全保存，留空保持不变，输入新密钥可覆盖）",
                Language::English => "•••••••••••• (saved — leave blank to keep, or enter new key)",
            }
        } else {
            "sk-..."
        };
        self.provider_ui.secret_input.update(cx, |i, cx| {
            i.set_placeholder(secret_ph, window, cx);
            i.set_value("", window, cx);
        });

        let pi_pid = prof.pi.as_ref().map(|x| x.provider_id.clone()).unwrap_or_else(|| "custom".into());
        let pi_api = prof.pi.as_ref().map(|x| x.api.clone()).unwrap_or_else(|| "openai-responses".into());
        self.provider_ui.pi_provider_id_input.update(cx, |i, cx| i.set_value(pi_pid, window, cx));
        self.provider_ui.pi_api_input.update(cx, |i, cx| i.set_value(pi_api, window, cx));

        self.provider_ui.codex_models = prof.codex.as_ref().and_then(|c| c.catalog.as_ref()).map(|cat| cat.models.clone()).unwrap_or_default();
        self.provider_ui.codex_selected_model = 0;
        self.provider_ui.pi_models = prof.pi.as_ref().map(|pi| pi.models.clone()).unwrap_or_default();

        let json_str = if prof.codex.is_some() {
            serde_json::to_string_pretty(&self.provider_ui.codex_models).unwrap_or_else(|_| "[]".into())
        } else if prof.pi.is_some() {
            serde_json::to_string_pretty(&self.provider_ui.pi_models).unwrap_or_else(|_| "[]".into())
        } else {
            "[]".into()
        };
        self.provider_ui.models_json_input.update(cx, |i, cx| i.set_value(json_str, window, cx));
        self.load_selected_codex_model_inputs(window, cx);
    }

    pub(in crate::ui) fn flush_selected_codex_model_inputs(&mut self, cx: &App)
    {
        let idx = self.provider_ui.codex_selected_model;
        let Some(m) = self.provider_ui.codex_models.get_mut(idx) else {
            return;
        };
        let slug = self.provider_ui.cm_slug_input.read(cx).value().trim().to_owned();
        if !slug.is_empty() {
            m.slug = slug;
        }
        let dn = self.provider_ui.cm_name_input.read(cx).value().trim().to_owned();
        m.display_name = if dn.is_empty() { None } else { Some(dn) };
        let desc = self.provider_ui.cm_desc_input.read(cx).value().trim().to_owned();
        m.description = if desc.is_empty() { None } else { Some(desc) };
        m.context_window = self.provider_ui.cm_ctx_input.read(cx).value().trim().parse::<u64>().ok();
        m.max_context_window = self.provider_ui.cm_max_ctx_input.read(cx).value().trim().parse::<u64>().ok();
        m.effective_context_window_percent = self.provider_ui.cm_eff_pct_input.read(cx).value().trim().parse::<u8>().ok().map(|v| v.clamp(1, 100));
        // `default_reasoning_level` and `supported_reasoning_levels` are updated directly by clickable toggle buttons (`#16`).
        let tm = self.provider_ui.cm_trunc_mode_input.read(cx).value().trim().to_owned();
        m.truncation_mode = if tm.is_empty() { None } else { Some(tm) };
        m.truncation_limit = self.provider_ui.cm_trunc_limit_input.read(cx).value().trim().parse::<u64>().ok();
        let dv = self.provider_ui.cm_def_verb_input.read(cx).value().trim().to_owned();
        m.default_verbosity = if dv.is_empty() { None } else { Some(dv) };
    }

    pub(in crate::ui) fn load_selected_codex_model_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if let Some(m) = self.provider_ui.codex_models.get(self.provider_ui.codex_selected_model).cloned() {
            self.provider_ui.cm_slug_input.update(cx, |i, cx| i.set_value(m.slug, window, cx));
            self.provider_ui
                .cm_name_input
                .update(cx, |i, cx| i.set_value(m.display_name.unwrap_or_default(), window, cx));
            self.provider_ui
                .cm_desc_input
                .update(cx, |i, cx| i.set_value(m.description.unwrap_or_default(), window, cx));
            self.provider_ui
                .cm_ctx_input
                .update(cx, |i, cx| i.set_value(m.context_window.map(|v| v.to_string()).unwrap_or_default(), window, cx));
            self.provider_ui
                .cm_max_ctx_input
                .update(cx, |i, cx| i.set_value(m.max_context_window.map(|v| v.to_string()).unwrap_or_default(), window, cx));
            self.provider_ui.cm_eff_pct_input.update(cx, |i, cx| {
                i.set_value(m.effective_context_window_percent.map(|v| v.to_string()).unwrap_or_default(), window, cx)
            });
            self.provider_ui
                .cm_trunc_mode_input
                .update(cx, |i, cx| i.set_value(m.truncation_mode.unwrap_or_else(|| "tokens".into()), window, cx));
            self.provider_ui
                .cm_trunc_limit_input
                .update(cx, |i, cx| i.set_value(m.truncation_limit.map(|v| v.to_string()).unwrap_or_default(), window, cx));
            self.provider_ui
                .cm_def_verb_input
                .update(cx, |i, cx| i.set_value(m.default_verbosity.unwrap_or_default(), window, cx));
        } else {
            for inp in [
                &self.provider_ui.cm_slug_input,
                &self.provider_ui.cm_name_input,
                &self.provider_ui.cm_desc_input,
                &self.provider_ui.cm_ctx_input,
                &self.provider_ui.cm_max_ctx_input,
                &self.provider_ui.cm_eff_pct_input,
                &self.provider_ui.cm_trunc_mode_input,
                &self.provider_ui.cm_trunc_limit_input,
                &self.provider_ui.cm_def_verb_input,
            ] {
                inp.update(cx, |i, cx| i.set_value("", window, cx));
            }
        }
    }

    pub(in crate::ui) fn save_workbench_profile(&mut self, agent: AgentKind, make_active: bool, open_preview: bool, window: &mut Window, cx: &mut Context<Self>)
    {
        let name = self.provider_ui.name_input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.state.push_toast(
                ToastLevel::Warning,
                match self.state.language {
                    Language::ZhCn => "请填写供应商配置名称",
                    Language::English => "Profile display name is required",
                },
            );
            return;
        }
        let mode = self.provider_ui.editor_mode;
        let url = self.provider_ui.url_input.read(cx).value().trim().to_owned();
        let raw_secret = self.provider_ui.secret_input.read(cx).value().trim().to_owned();
        if raw_secret.contains('•') {
            self.state.push_toast(
                ToastLevel::Warning,
                match self.state.language {
                    Language::ZhCn => "请勿在 API Key 中包含占位符圆点字符",
                    Language::English => "API Key cannot contain mask bullet characters",
                },
            );
            return;
        }
        let secret = if raw_secret.is_empty() || raw_secret == SAVED_KEY_MASK {
            None
        } else {
            Some(TransientSecretPayload { value: raw_secret })
        };
        let id = self
            .provider_ui
            .selected_profile_id
            .clone()
            .unwrap_or_else(|| format!("prof-{}-{}", agent.key(), chrono::Utc::now().timestamp_millis()));

        let codex_profile = if agent == AgentKind::Codex && mode == ProviderMode::ThirdParty {
            let models: Vec<CodexModelDto> = if self.provider_ui.codex_json_mode {
                let raw = self.provider_ui.models_json_input.read(cx).value().to_string();
                if raw.trim().is_empty() {
                    Vec::new()
                } else {
                    match serde_json::from_str(raw.trim()) {
                        Ok(parsed) => parsed,
                        Err(_) => {
                            self.state.push_toast(
                                ToastLevel::Error,
                                i18n::pick(self.state.language, "Codex 模型列表 JSON 格式无效，请检查语法。", "Invalid Codex Models JSON syntax."),
                            );
                            return;
                        }
                    }
                }
            } else {
                self.flush_selected_codex_model_inputs(cx);
                self.provider_ui.codex_models.clone()
            };
            Some(CodexProfileDto {
                base_url: url.clone(),
                catalog: if models.is_empty() { None } else { Some(CodexCatalogDto { models }) },
            })
        } else {
            None
        };

        let pi_profile = if agent == AgentKind::Pi && mode == ProviderMode::ThirdParty {
            let models: Vec<PiModelDto> = if self.provider_ui.codex_json_mode {
                let raw = self.provider_ui.models_json_input.read(cx).value().to_string();
                if raw.trim().is_empty() {
                    Vec::new()
                } else {
                    match serde_json::from_str(raw.trim()) {
                        Ok(parsed) => parsed,
                        Err(_) => {
                            self.state.push_toast(
                                ToastLevel::Error,
                                i18n::pick(self.state.language, "Pi 模型列表 JSON 格式无效，请检查语法。", "Invalid Pi Models JSON syntax."),
                            );
                            return;
                        }
                    }
                }
            } else {
                self.provider_ui.pi_models.clone()
            };
            let pid = self.provider_ui.pi_provider_id_input.read(cx).value().trim().to_owned();
            let api = self.provider_ui.pi_api_input.read(cx).value().trim().to_owned();
            Some(PiProfileDto {
                provider_id: if pid.is_empty() { "custom".into() } else { pid },
                base_url: url.clone(),
                api: if api.is_empty() { "openai-responses".into() } else { api },
                models,
            })
        } else {
            None
        };

        let dto = ProviderProfileDto {
            id: id.clone(),
            name,
            mode,
            has_saved_secret: secret.is_some() || self.provider_ui.editor_has_saved_secret,
            codex: codex_profile,
            antigravity: if agent == AgentKind::Antigravity && mode == ProviderMode::ThirdParty {
                Some(AntigravityProfileDto {
                    url,
                    wire_protocol: self.provider_ui.editor_wire,
                })
            } else {
                None
            },
            pi: pi_profile,
            updated_at: None,
        };

        if self.state.save_provider_profile(agent, dto, secret, make_active).is_ok() {
            self.provider_ui.creating_new = false;
            self.provider_ui.selected_profile_id = Some(id.clone());
            self.provider_ui.editor_loaded_key.clear();
            self.sync_provider_workbench_editor(agent, window, cx);
            self.state.push_toast(
                ToastLevel::Success,
                match self.state.language {
                    Language::ZhCn => "供应商配置已保存到数据库",
                    Language::English => "Provider profile saved",
                },
            );
            if open_preview && self.state.preview_provider_apply(agent, &id, None).is_ok() {
                self.provider_ui.workbench_tab = 1;
            }
        }
    }
}
