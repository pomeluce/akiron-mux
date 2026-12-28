//! Cohesive UI sub-domain state modules partitioned out of `AkironMuxApp` (`C4`).
//!
//! Keeps root shell state compact while isolating each feature's input entities and draft state:
//! - `BrowserSettingsUi`: Settings → Browser sub-pages (extensions, passwords, contacts)
//! - `ProviderWorkbenchUi`: Settings → Models & Providers inline v2 workbench
//! - `SkillEditorUi`: Settings → Plugins / Skills multi-file package & import editor
//! - `ScheduleEditorUi`: Scheduled Tasks creation/editing modal & draft state

use std::collections::HashSet;

use akmux_protocol::*;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::*;

use super::automations;
use crate::i18n;

pub(in crate::ui) struct BrowserSettingsUi
{
    pub ext_search_input: Entity<InputState>,
    pub ext_install_input: Entity<InputState>,
    pub pwd_search_input: Entity<InputState>,
    pub pwd_origin_input: Entity<InputState>,
    pub pwd_user_input: Entity<InputState>,
    pub pwd_pass_input: Entity<InputState>,
    pub contact_name_input: Entity<InputState>,
    pub contact_email_input: Entity<InputState>,
    pub contact_phone_input: Entity<InputState>,
    pub contact_addr_input: Entity<InputState>,
}

impl BrowserSettingsUi
{
    pub fn new(lang: i18n::Language, window: &mut Window, cx: &mut App) -> Self
    {
        Self {
            ext_search_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(match lang {
                    i18n::Language::ZhCn => "搜索已安装的扩展程序…",
                    i18n::Language::English => "Search installed extensions…",
                })
            }),
            ext_install_input: cx.new(|cx| InputState::new(window, cx).placeholder("Chrome Web Store URL / Extension ID / .crx / .zip")),
            pwd_search_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(match lang {
                    i18n::Language::ZhCn => "搜索网站或用户名…",
                    i18n::Language::English => "Search sites or usernames…",
                })
            }),
            pwd_origin_input: cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com")),
            pwd_user_input: cx.new(|cx| InputState::new(window, cx).placeholder("username or email")),
            pwd_pass_input: cx.new(|cx| InputState::new(window, cx).placeholder("password")),
            contact_name_input: cx.new(|cx| InputState::new(window, cx).placeholder("Full name")),
            contact_email_input: cx.new(|cx| InputState::new(window, cx).placeholder("email@example.com")),
            contact_phone_input: cx.new(|cx| InputState::new(window, cx).placeholder("+86 ...")),
            contact_addr_input: cx.new(|cx| InputState::new(window, cx).placeholder("Street address")),
        }
    }
}

pub(in crate::ui) struct ProviderWorkbenchUi
{
    pub workbench_tab: u8, // 0=Profiles, 1=Preview, 2=Backups, 3=Import
    pub creating_new: bool,
    pub selected_profile_id: Option<String>,
    pub editor_mode: ProviderMode,
    pub editor_wire: WireProtocol,
    pub editor_has_saved_secret: bool,
    pub editor_loaded_key: String,
    pub codex_models: Vec<CodexModelDto>,
    pub codex_selected_model: usize,
    pub codex_json_mode: bool,
    pub pi_models: Vec<PiModelDto>,
    pub apply_force_override: bool,
    pub name_input: Entity<InputState>,
    pub url_input: Entity<InputState>,
    pub secret_input: Entity<InputState>,
    pub pi_provider_id_input: Entity<InputState>,
    pub pi_api_input: Entity<InputState>,
    pub models_json_input: Entity<TextareaState>,
    pub import_name_input: Entity<InputState>,
    pub cm_slug_input: Entity<InputState>,
    pub cm_name_input: Entity<InputState>,
    pub cm_desc_input: Entity<InputState>,
    pub cm_ctx_input: Entity<InputState>,
    pub cm_max_ctx_input: Entity<InputState>,
    pub cm_eff_pct_input: Entity<InputState>,
    pub cm_trunc_mode_input: Entity<InputState>,
    pub cm_trunc_limit_input: Entity<InputState>,
    pub cm_def_verb_input: Entity<InputState>,
}

impl ProviderWorkbenchUi
{
    pub fn new(window: &mut Window, cx: &mut App) -> Self
    {
        Self {
            workbench_tab: 0,
            creating_new: false,
            selected_profile_id: None,
            editor_mode: ProviderMode::ThirdParty,
            editor_wire: WireProtocol::Genai,
            editor_has_saved_secret: false,
            editor_loaded_key: String::new(),
            codex_models: Vec::new(),
            codex_selected_model: 0,
            codex_json_mode: false,
            pi_models: Vec::new(),
            apply_force_override: false,
            name_input: cx.new(|cx| InputState::new(window, cx).placeholder("Profile display name")),
            url_input: cx.new(|cx| InputState::new(window, cx).placeholder("https://api.example.com/v1")),
            secret_input: cx.new(|cx| InputState::new(window, cx).placeholder("API Key")),
            pi_provider_id_input: cx.new(|cx| InputState::new(window, cx).placeholder("custom-provider")),
            pi_api_input: cx.new(|cx| InputState::new(window, cx).placeholder("openai-responses")),
            models_json_input: cx.new(|cx| {
                let mut s = TextareaState::new(window, cx).placeholder("[]");
                s.set_auto_grow(3, 12, cx);
                s
            }),
            import_name_input: cx.new(|cx| InputState::new(window, cx).placeholder("Imported Profile")),
            cm_slug_input: cx.new(|cx| InputState::new(window, cx).placeholder("gpt-5.4")),
            cm_name_input: cx.new(|cx| InputState::new(window, cx).placeholder("GPT-5.4")),
            cm_desc_input: cx.new(|cx| InputState::new(window, cx).placeholder("Model description")),
            cm_ctx_input: cx.new(|cx| InputState::new(window, cx).placeholder("272000")),
            cm_max_ctx_input: cx.new(|cx| InputState::new(window, cx).placeholder("400000")),
            cm_eff_pct_input: cx.new(|cx| InputState::new(window, cx).placeholder("95")),
            cm_trunc_mode_input: cx.new(|cx| InputState::new(window, cx).placeholder("tokens")),
            cm_trunc_limit_input: cx.new(|cx| InputState::new(window, cx).placeholder("10000")),
            cm_def_verb_input: cx.new(|cx| InputState::new(window, cx).placeholder("medium")),
        }
    }
}

pub(in crate::ui) struct SkillEditorUi
{
    pub search_input: Entity<InputState>,
    pub name_input: Entity<InputState>,
    pub desc_input: Entity<InputState>,
    pub body_input: Entity<TextareaState>,
    pub import_source_input: Entity<InputState>,
    pub new_file_input: Entity<InputState>,
    pub import_mode: u8, // 0=ZIP, 1=Online URL, 2=Local Dir
    pub editor_files: Vec<SkillPackageFile>,
    pub editor_dirs: Vec<String>,
    pub editor_selected_dir: Option<String>,
    pub editor_collapsed_dirs: HashSet<String>,
    pub editor_add_mode: u8, // 0=hidden, 1=file, 2=folder
    pub editor_deleted_files: Vec<String>,
    pub editor_active_file: String,
    pub target_scope: SkillScope,
    pub target_agent: Option<AgentKind>,
}

impl SkillEditorUi
{
    pub fn new(lang: i18n::Language, window: &mut Window, cx: &mut App) -> Self
    {
        Self {
            search_input: cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "nav.search"))),
            name_input: cx.new(|cx| InputState::new(window, cx).placeholder("my-skill-name")),
            desc_input: cx.new(|cx| InputState::new(window, cx).placeholder("Short description")),
            body_input: cx.new(|cx| TextareaState::new(window, cx).placeholder("# Skill instructions…")),
            import_source_input: cx.new(|cx| InputState::new(window, cx).placeholder("https://... or /path/to/skill.zip")),
            new_file_input: cx.new(|cx| InputState::new(window, cx).placeholder("name…")),
            import_mode: 0,
            editor_files: Vec::new(),
            editor_dirs: Vec::new(),
            editor_selected_dir: None,
            editor_collapsed_dirs: HashSet::new(),
            editor_add_mode: 0,
            editor_deleted_files: Vec::new(),
            editor_active_file: "SKILL.md".into(),
            target_scope: SkillScope::SharedGlobal,
            target_agent: None,
        }
    }
}

pub(in crate::ui) struct ScheduleEditorUi
{
    pub title_input: Entity<InputState>,
    pub prompt_input: Entity<TextareaState>,
    pub cron_input: Entity<InputState>,
    pub draft: automations::ScheduleEditorDraft,
}

impl ScheduleEditorUi
{
    pub fn new(lang: i18n::Language, window: &mut Window, cx: &mut App) -> Self
    {
        Self {
            title_input: cx.new(|cx| InputState::new(window, cx).placeholder(i18n::pick(lang, "任务名称（如：每日工作总结）", "Task title (e.g. Daily Summary)"))),
            prompt_input: cx.new(|cx| {
                let mut s = TextareaState::new(window, cx).placeholder(i18n::pick(lang, "输入定时执行的具体任务内容…", "Enter the task instructions to execute…"));
                s.set_auto_grow(6, 12, cx);
                s
            }),
            cron_input: cx.new(|cx| InputState::new(window, cx).placeholder("0 18 * * 1-5")),
            draft: automations::ScheduleEditorDraft::default(),
        }
    }
}
