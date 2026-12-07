mod chrome;
mod overview;
mod settings;
mod workbench;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use akmux_core::core::apply::ApplyOptions;
use akmux_core::core::backup::BackupRecord;
use akmux_core::core::config::ConfigStore;
use akmux_core::core::import::ImportPreview;
use akmux_core::core::model::{
    compose_claude_model, split_claude_1m_suffix, AntigravityProfile, AppConfig, ClaudeProfile, CodexProfile, Language, LinuxTitlebarStyle, Profile, ProfileMode, SyncState,
    Target, TargetStatus, ThemeModePreference, ToolId, UiSettings, WireProtocol,
};
use akmux_core::core::service::{blank_profile, AkmuxService, ApplyPreview, ToolStatus};
use akmux_core::targets::discovery::{native_target, RefreshOptions};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::IconName;
#[cfg(target_os = "windows")]
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::*;
#[cfg(target_os = "macos")]
use gpui_kit::WindowControlArea;
use gpui_kit::{
    div, hsla, point, px, size, AnyElement, App, Bounds, Context, Entity, FontFallbacks, FontWeight, Hsla, IntoElement, KeyDownEvent, MouseButton, Render, SharedString,
    Subscription, Task, Window, WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowOptions,
};

use crate::gui::catalog_editor::CatalogEditorState;
use crate::gui::i18n;
use crate::gui::icons;
use crate::gui::theme::{self, glass_card_elevated, glass_pill_button, palette, Palette, PillVariant};

pub(super) const RAIL_WIDTH: f32 = 244.;
pub(super) const SAVED_KEY_MASK: &str = "****************";
const TOAST_INFO_DURATION: Duration = Duration::from_secs(4);
const TOAST_ERROR_DURATION: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClaudeModelField
{
    Model,
    Opus,
    Sonnet,
    Haiku,
    Fable,
    Subagent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ClaudeContext1m
{
    pub(super) model: bool,
    pub(super) opus: bool,
    pub(super) sonnet: bool,
    pub(super) haiku: bool,
    pub(super) fable: bool,
    pub(super) subagent: bool,
}

impl ClaudeContext1m
{
    pub(super) fn get(self, field: ClaudeModelField) -> bool
    {
        match field {
            ClaudeModelField::Model => self.model,
            ClaudeModelField::Opus => self.opus,
            ClaudeModelField::Sonnet => self.sonnet,
            ClaudeModelField::Haiku => self.haiku,
            ClaudeModelField::Fable => self.fable,
            ClaudeModelField::Subagent => self.subagent,
        }
    }

    pub(super) fn toggle(&mut self, field: ClaudeModelField)
    {
        let slot = match field {
            ClaudeModelField::Model => &mut self.model,
            ClaudeModelField::Opus => &mut self.opus,
            ClaudeModelField::Sonnet => &mut self.sonnet,
            ClaudeModelField::Haiku => &mut self.haiku,
            ClaudeModelField::Fable => &mut self.fable,
            ClaudeModelField::Subagent => &mut self.subagent,
        };
        *slot = !*slot;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EditorSnapshot
{
    mode: ProfileMode,
    wire: WireProtocol,
    name: String,
    url: String,
    model: String,
    opus: String,
    sonnet: String,
    haiku: String,
    fable: String,
    subagent: String,
    claude_1m: ClaudeContext1m,
    catalog: String,
}

#[derive(Clone, Debug)]
pub(super) enum PendingNavigation
{
    ToOverview,
    ToSettings,
    ToWorkbench
    {
        tool: ToolId,
        tab: WorkbenchTab,
        profile_id: Option<String>,
        reset_editor: bool,
    },
    ToNewProfile(ToolId),
    SwitchEnv
    {
        target_id: String,
        tool: ToolId,
        tab: WorkbenchTab,
    },
    ActivateProfile
    {
        tool: ToolId,
        profile_id: String,
    },
    ConfirmImport,
    CloseWindow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorkbenchTab
{
    Profiles,
    Preview,
    Backups,
    Import,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel
{
    Overview,
    Workbench
    {
        tool: ToolId,
        tab: WorkbenchTab,
    },
    Settings,
}

#[derive(Clone, Debug)]
pub(super) struct Message
{
    pub(super) id: u64,
    pub(super) text: String,
    pub(super) error: bool,
}

#[derive(Clone)]
pub(super) struct EditorInputs
{
    pub(super) name: Entity<InputState>,
    pub(super) url: Entity<InputState>,
    pub(super) key: Entity<InputState>,
    pub(super) model: Entity<InputState>,
    pub(super) opus: Entity<InputState>,
    pub(super) sonnet: Entity<InputState>,
    pub(super) haiku: Entity<InputState>,
    pub(super) fable: Entity<InputState>,
    pub(super) subagent: Entity<InputState>,
}

pub(super) struct EditorState
{
    pub(super) tool: ToolId,
    pub(super) profile_id: Option<String>,
    pub(super) mode: ProfileMode,
    pub(super) wire: WireProtocol,
    pub(super) inputs: EditorInputs,
    pub(super) claude_1m: ClaudeContext1m,
    pub(super) has_saved_key: bool,
    pub(super) baseline: EditorSnapshot,
    pub(super) catalog: CatalogEditorState,
    pub(super) error: Option<String>,
    pub(super) confirm_delete: bool,
    pub(super) preview: Option<ApplyPreview>,
    _key_subscription: Subscription,
}

pub(super) struct ImportState
{
    pub(super) target_id: String,
    pub(super) tool: ToolId,
    pub(super) preview: ImportPreview,
    pub(super) name: Entity<InputState>,
    pub(super) import_secret: bool,
    pub(super) error: Option<String>,
}

pub struct AkmuxApp
{
    pub(super) service: Option<Arc<AkmuxService>>,
    pub(super) config: AppConfig,
    pub(super) selected_target: Option<String>,
    pub(super) statuses: BTreeMap<ToolId, ToolStatus>,
    pub(super) targets_refreshing: bool,
    pub(super) targets_refresh_gen: u64,
    pub(super) targets_refresh_task: Option<Task<()>>,
    pub(super) status_loading: bool,
    pub(super) status_gen: u64,
    pub(super) status_task: Option<Task<()>>,
    pub(super) preview_loading: bool,
    pub(super) preview_gen: u64,
    pub(super) preview_task: Option<Task<()>>,
    pub(super) import_loading: bool,
    pub(super) import_gen: u64,
    pub(super) import_task: Option<Task<()>>,
    pub(super) panel: Panel,
    pub(super) editor: Option<EditorState>,
    pub(super) pending_nav: Option<PendingNavigation>,
    pub(super) allow_close_once: bool,
    pub(super) backups: Vec<BackupRecord>,
    pub(super) pending_restore: Option<String>,
    pub(super) import: Option<ImportState>,
    pub(super) message: Option<Message>,
    pub(super) message_seq: u64,
    pub(super) message_timer: Option<Task<()>>,
    pub(super) warnings: Vec<String>,
    pub(super) fatal: Option<String>,
    pub(super) system_is_light: bool,
    pub(super) last_theme_state: Option<(bool, bool, bool)>,
    #[cfg(target_os = "linux")]
    pub(super) drag_pending: bool,
    _subscriptions: Vec<Subscription>,
}

fn detect_fallback_language() -> Language
{
    let locale = std::env::var("LC_ALL").ok().or_else(|| std::env::var("LANG").ok()).unwrap_or_default();
    if locale.trim_start().to_ascii_lowercase().starts_with("en") {
        Language::English
    } else {
        Language::ZhCn
    }
}

impl AkmuxApp
{
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self
    {
        let fallback_lang = detect_fallback_language();
        let mut fatal = None;
        let service = match AkmuxService::open_default() {
            Ok(service) => Some(Arc::new(service)),
            Err(error) => {
                fatal = Some(i18n::localized_error(fallback_lang, &error));
                None
            }
        };

        let mut config = AppConfig::default();
        let warnings = Vec::new();
        if let Some(service) = &service {
            match service.load() {
                Ok(loaded) => {
                    config = loaded;
                }
                Err(error) => {
                    fatal = Some(i18n::localized_error(fallback_lang, &error));
                }
            }
        }
        if fatal.is_none() && !config.targets.iter().any(|target| target.status != TargetStatus::Missing) {
            config.targets.push(native_target());
        }

        let selected_target = config
            .targets
            .iter()
            .find(|target| target.status == TargetStatus::Ready)
            .or_else(|| config.targets.iter().find(|target| target.status != TargetStatus::Missing))
            .map(|target| target.id.clone());

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| {
            this.system_is_light = is_light_appearance(window.appearance());
            this.sync_visual_theme(window, cx);
            cx.notify();
        }));
        #[cfg(target_os = "linux")]
        subscriptions.push(cx.observe_button_layout_changed(window, |_this, _window, cx| {
            cx.notify();
        }));

        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.allow_close_once {
                    this.allow_close_once = false;
                    return true;
                }
                if this.is_editor_dirty(cx) {
                    if this.pending_nav.is_none() {
                        this.pending_nav = Some(PendingNavigation::CloseWindow);
                        window.blur(cx);
                        cx.notify();
                    }
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });

        let mut app = Self {
            service,
            config,
            selected_target,
            statuses: BTreeMap::new(),
            targets_refreshing: false,
            targets_refresh_gen: 0,
            targets_refresh_task: None,
            status_loading: false,
            status_gen: 0,
            status_task: None,
            preview_loading: false,
            preview_gen: 0,
            preview_task: None,
            import_loading: false,
            import_gen: 0,
            import_task: None,
            panel: Panel::Overview,
            editor: None,
            pending_nav: None,
            allow_close_once: false,
            backups: Vec::new(),
            pending_restore: None,
            import: None,
            message: None,
            message_seq: 0,
            message_timer: None,
            warnings,
            fatal,
            system_is_light: is_light_appearance(window.appearance()),
            last_theme_state: None,
            #[cfg(target_os = "linux")]
            drag_pending: false,
            _subscriptions: subscriptions,
        };
        app.sync_visual_theme(window, cx);
        if app.fatal.is_none() {
            app.refresh_statuses(cx);
            app.start_target_refresh(false, false, window, cx);
        }
        app
    }

    pub(super) fn effective_light(&self) -> bool
    {
        match self.config.ui.theme {
            ThemeModePreference::System => self.system_is_light,
            ThemeModePreference::Light => true,
            ThemeModePreference::Dark => false,
        }
    }

    pub(super) fn sync_visual_theme(&mut self, window: &mut Window, cx: &mut App)
    {
        let light = self.effective_light();
        let state = (light, self.config.ui.reduce_transparency, self.config.ui.reduce_motion);
        if self.last_theme_state == Some(state) {
            return;
        }
        self.last_theme_state = Some(state);
        let p = self.palette();
        window.set_background_appearance(if p.opaque {
            WindowBackgroundAppearance::Opaque
        } else {
            WindowBackgroundAppearance::Blurred
        });
        theme::apply_gpui_theme(p, self.config.ui.reduce_motion, cx);
    }

    pub(super) fn language(&self) -> Language
    {
        self.config.ui.language
    }

    pub(super) fn tr(&self, key: &str) -> &'static str
    {
        i18n::text(self.language(), key)
    }

    pub(super) fn palette(&self) -> Palette
    {
        palette(self.effective_light(), self.config.ui.reduce_transparency)
    }

    pub(super) fn current_target(&self) -> Option<&Target>
    {
        let id = self.selected_target.as_deref()?;
        self.config.targets.iter().find(|target| target.id == id)
    }

    pub(super) fn current_tool_status(&self, tool: ToolId) -> Option<&ToolStatus>
    {
        self.statuses.get(&tool)
    }

    pub(super) fn visible_targets(&self) -> Vec<Target>
    {
        self.config.targets.iter().filter(|target| target.status != TargetStatus::Missing).cloned().collect()
    }

    pub(super) fn refresh_statuses(&mut self, cx: &mut Context<Self>)
    {
        self.status_gen = self.status_gen.wrapping_add(1);
        let gen = self.status_gen;
        if self.fatal.is_some() {
            self.statuses.clear();
            self.status_loading = false;
            self.status_task = None;
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            self.statuses.clear();
            self.status_loading = false;
            self.status_task = None;
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            self.statuses.clear();
            self.status_loading = false;
            self.status_task = None;
            return;
        };

        self.status_loading = true;
        let config_snapshot = self.config.clone();
        self.status_task = Some(cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    ToolId::ALL
                        .into_iter()
                        .map(|tool| (tool, service.status(&config_snapshot, &target_id, tool)))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.status_gen != gen {
                    return;
                }
                this.status_loading = false;
                this.statuses.clear();
                for (tool, result) in results {
                    match result {
                        Ok(status) => {
                            this.statuses.insert(tool, status);
                        }
                        Err(error) => {
                            this.fail(i18n::localized_error(this.language(), &error), cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn cancel_tab_loads(&mut self)
    {
        self.preview_gen = self.preview_gen.wrapping_add(1);
        self.preview_loading = false;
        self.preview_task = None;
        self.import_gen = self.import_gen.wrapping_add(1);
        self.import_loading = false;
        self.import_task = None;
    }

    fn ensure_selection(&mut self)
    {
        let valid = self
            .selected_target
            .as_ref()
            .is_some_and(|id| self.config.targets.iter().any(|target| &target.id == id && target.status != TargetStatus::Missing));
        if !valid {
            self.selected_target = self
                .config
                .targets
                .iter()
                .find(|target| target.status == TargetStatus::Ready)
                .or_else(|| self.config.targets.iter().find(|target| target.status != TargetStatus::Missing))
                .map(|target| target.id.clone());
        }
    }

    fn guard_fatal(&mut self, cx: &mut Context<Self>) -> bool
    {
        if let Some(fatal) = &self.fatal {
            self.fail(fatal.clone(), cx);
            true
        } else {
            false
        }
    }

    pub(super) fn select_target(&mut self, id: String, cx: &mut Context<Self>)
    {
        if self.selected_target.as_deref() != Some(id.as_str()) {
            self.statuses.clear();
        }
        self.selected_target = Some(id);
        self.panel = Panel::Overview;
        self.editor = None;
        self.pending_nav = None;
        self.import = None;
        self.pending_restore = None;
        self.backups.clear();
        self.cancel_tab_loads();
        self.refresh_statuses(cx);
        cx.notify();
    }

    fn switch_environment(&mut self, target_id: String, tool: ToolId, tab: WorkbenchTab, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.selected_target.as_deref() != Some(target_id.as_str()) {
            self.statuses.clear();
        }
        self.selected_target = Some(target_id);
        self.editor = None;
        self.pending_nav = None;
        self.import = None;
        self.pending_restore = None;
        self.backups.clear();
        self.cancel_tab_loads();
        self.refresh_statuses(cx);
        self.open_workbench(tool, tab, None, true, window, cx);
    }

    pub(super) fn start_target_refresh(&mut self, probe_stopped_wsl: bool, notify_on_complete: bool, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };

        self.targets_refresh_gen = self.targets_refresh_gen.wrapping_add(1);
        let gen = self.targets_refresh_gen;
        self.targets_refreshing = true;
        let config_snapshot = self.config.clone();

        self.targets_refresh_task = Some(cx.spawn_in(window, async move |this, cx| {
            let discovered = cx
                .background_executor()
                .spawn(async move { service.collect_target_refresh(&config_snapshot, RefreshOptions { probe_stopped_wsl }) })
                .await;

            let _ = this.update_in(cx, |this, window, cx| {
                if this.targets_refresh_gen != gen {
                    return;
                }
                this.targets_refreshing = false;
                let Some(service) = this.service.as_ref().cloned() else {
                    cx.notify();
                    return;
                };
                let prev_target = this.selected_target.clone();
                match service.apply_target_refresh(&mut this.config, discovered) {
                    Ok(warnings) => {
                        this.warnings = warnings;
                        this.ensure_selection();
                        let target_changed = this.selected_target != prev_target;
                        if target_changed {
                            this.statuses.clear();
                            this.editor = None;
                            this.pending_nav = None;
                            this.import = None;
                            this.pending_restore = None;
                            this.backups.clear();
                            this.cancel_tab_loads();
                        }
                        this.refresh_statuses(cx);
                        if target_changed {
                            if let Panel::Workbench { tool, tab } = this.panel {
                                this.open_workbench(tool, tab, None, true, window, cx);
                            }
                        }
                        if notify_on_complete {
                            this.info(this.tr("message.refreshed").to_owned(), cx);
                        }
                    }
                    Err(error) => {
                        let message = i18n::localized_error(this.language(), &error);
                        if notify_on_complete {
                            this.fail(message, cx);
                        } else {
                            this.warnings.push(message);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        self.start_target_refresh(true, true, window, cx);
        cx.notify();
    }

    pub(super) fn open_workbench(&mut self, tool: ToolId, tab: WorkbenchTab, profile_id: Option<String>, reset_editor: bool, window: &mut Window, cx: &mut Context<Self>)
    {
        self.panel = Panel::Workbench { tool, tab };
        self.pending_restore = None;

        let need_new_editor = reset_editor || self.editor.as_ref().is_none_or(|editor| editor.tool != tool);
        if need_new_editor {
            let target_profile_id = profile_id.or_else(|| self.current_target().and_then(|t| t.tool(tool).active_profile_id.clone()));
            self.load_editor_state(tool, target_profile_id, window, cx);
        }

        if tab != WorkbenchTab::Preview {
            self.preview_gen = self.preview_gen.wrapping_add(1);
            self.preview_loading = false;
            self.preview_task = None;
        }
        if tab != WorkbenchTab::Import {
            self.import_gen = self.import_gen.wrapping_add(1);
            self.import_loading = false;
            self.import_task = None;
        }

        match tab {
            WorkbenchTab::Profiles => {}
            WorkbenchTab::Preview => {
                self.load_preview_for_workbench(tool, cx);
            }
            WorkbenchTab::Backups => {
                self.load_backups_for(tool, cx);
            }
            WorkbenchTab::Import => {
                self.load_import_for(tool, window, cx);
            }
        }
        cx.notify();
    }

    fn load_editor_state(&mut self, tool: ToolId, profile_id: Option<String>, window: &mut Window, cx: &mut Context<Self>)
    {
        let profile = profile_id.as_ref().and_then(|id| {
            self.current_target()
                .and_then(|target| target.tool(tool).profiles.iter().find(|profile| &profile.id == id))
                .cloned()
        });
        let has_saved_key = match (self.service.as_ref(), self.selected_target.as_deref(), profile.as_ref()) {
            (Some(service), Some(target_id), Some(existing)) if existing.mode == ProfileMode::ThirdParty => {
                service.profile_credential_available(target_id, tool, existing) == Some(true)
            }
            _ => false,
        };
        let working = profile
            .clone()
            .unwrap_or_else(|| blank_profile(tool, format!("{} {}", tool.display_name(), self.tr("editor.new")), ProfileMode::ThirdParty));
        let mode = working.mode;
        let wire = working.antigravity.as_ref().map(|settings| settings.wire_protocol).unwrap_or_default();
        let initial_key = if has_saved_key { SAVED_KEY_MASK } else { "" };
        let (inputs, claude_1m) = EditorInputs::new(window, cx, self.language(), &working, initial_key);
        let key_subscription = cx.subscribe_in(&inputs.key, window, |this, entity, event: &InputEvent, window, cx| {
            let has_saved = this.editor.as_ref().is_some_and(|e| e.has_saved_key);
            if !has_saved {
                return;
            }
            match event {
                InputEvent::Focus if entity.read(cx).value().as_str() == SAVED_KEY_MASK => {
                    entity.update(cx, |state, cx| state.set_value("", window, cx));
                }
                InputEvent::Blur if entity.read(cx).value().is_empty() => {
                    entity.update(cx, |state, cx| state.set_value(SAVED_KEY_MASK, window, cx));
                }
                _ => {}
            }
        });
        let catalog = CatalogEditorState::new(window, cx, working.codex.as_ref().and_then(|c| c.catalog.as_ref()));
        let baseline = EditorSnapshot::capture(mode, wire, &inputs, claude_1m, &catalog, cx);
        self.editor = Some(EditorState {
            tool,
            profile_id: profile.map(|profile| profile.id),
            mode,
            wire,
            inputs,
            claude_1m,
            has_saved_key,
            baseline,
            catalog,
            error: None,
            confirm_delete: false,
            preview: None,
            _key_subscription: key_subscription,
        });
    }

    pub(super) fn is_editor_dirty(&self, cx: &App) -> bool
    {
        let Some(editor) = &self.editor else {
            return false;
        };
        if editor.snapshot(cx) != editor.baseline {
            return true;
        }
        if editor.mode == ProfileMode::ThirdParty {
            let key = editor.inputs.key.read(cx).value().to_string();
            let trimmed = key.trim();
            !trimmed.is_empty() && trimmed != SAVED_KEY_MASK
        } else {
            false
        }
    }

    fn navigation_discards_editor(&self, nav: &PendingNavigation) -> bool
    {
        let Some(editor) = &self.editor else {
            return false;
        };
        match nav {
            PendingNavigation::ToOverview
            | PendingNavigation::ToSettings
            | PendingNavigation::ToNewProfile(_)
            | PendingNavigation::SwitchEnv { .. }
            | PendingNavigation::ActivateProfile { .. }
            | PendingNavigation::ConfirmImport
            | PendingNavigation::CloseWindow => true,
            PendingNavigation::ToWorkbench {
                tool, profile_id, reset_editor, ..
            } => *tool != editor.tool || *reset_editor || (profile_id.is_some() && editor.profile_id.as_ref() != profile_id.as_ref()),
        }
    }

    pub(super) fn request_navigation(&mut self, nav: PendingNavigation, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.navigation_discards_editor(&nav) && self.is_editor_dirty(cx) {
            self.pending_nav = Some(nav);
            window.blur(cx);
            cx.notify();
            return;
        }
        self.execute_navigation(nav, window, cx);
    }

    fn execute_navigation(&mut self, nav: PendingNavigation, window: &mut Window, cx: &mut Context<Self>)
    {
        self.pending_nav = None;
        match nav {
            PendingNavigation::ToOverview => {
                self.cancel_tab_loads();
                self.editor = None;
                self.panel = Panel::Overview;
                cx.notify();
            }
            PendingNavigation::ToSettings => {
                self.cancel_tab_loads();
                self.editor = None;
                self.panel = Panel::Settings;
                cx.notify();
            }
            PendingNavigation::ToWorkbench {
                tool,
                tab,
                profile_id,
                reset_editor,
            } => {
                self.open_workbench(tool, tab, profile_id, reset_editor, window, cx);
            }
            PendingNavigation::ToNewProfile(tool) => {
                self.open_new_profile(tool, window, cx);
            }
            PendingNavigation::SwitchEnv { target_id, tool, tab } => {
                self.switch_environment(target_id, tool, tab, window, cx);
            }
            PendingNavigation::ActivateProfile { tool, profile_id } => {
                self.activate_profile(tool, profile_id, window, cx);
            }
            PendingNavigation::ConfirmImport => {
                self.confirm_import(window, cx);
            }
            PendingNavigation::CloseWindow => {
                self.allow_close_once = true;
                window.remove_window();
            }
        }
    }

    pub(super) fn load_preview_for_workbench(&mut self, tool: ToolId, cx: &mut Context<Self>)
    {
        self.preview_gen = self.preview_gen.wrapping_add(1);
        let gen = self.preview_gen;
        if let Some(editor) = self.editor.as_mut().filter(|e| e.tool == tool) {
            editor.preview = None;
        }
        if self.fatal.is_some() {
            self.preview_loading = false;
            self.preview_task = None;
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            self.preview_loading = false;
            self.preview_task = None;
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            self.preview_loading = false;
            self.preview_task = None;
            return;
        };
        let profile_id = self
            .editor
            .as_ref()
            .filter(|e| e.tool == tool)
            .and_then(|e| e.profile_id.clone())
            .or_else(|| self.current_target().and_then(|t| t.tool(tool).active_profile_id.clone()));
        let Some(profile_id) = profile_id else {
            self.preview_loading = false;
            self.preview_task = None;
            return;
        };

        self.preview_loading = true;
        let config_snapshot = self.config.clone();
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let target_id = target_id.clone();
                    async move { service.preview_profile(&config_snapshot, &target_id, tool, &profile_id) }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.preview_gen != gen || this.selected_target.as_deref() != Some(target_id.as_str()) {
                    return;
                }
                this.preview_loading = false;
                match result {
                    Ok(preview) => {
                        if let Some(editor) = this.editor.as_mut().filter(|e| e.tool == tool) {
                            editor.preview = Some(preview);
                            editor.error = None;
                        }
                    }
                    Err(error) => {
                        if let Some(editor) = this.editor.as_mut().filter(|e| e.tool == tool) {
                            editor.preview = None;
                        }
                        let message = i18n::localized_error(this.language(), &error);
                        this.editor_error(message, cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn load_backups_for(&mut self, tool: ToolId, cx: &mut Context<Self>)
    {
        self.backups.clear();
        if self.fatal.is_some() {
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        match service.backup_list(&target_id, tool) {
            Ok(mut backups) => {
                backups.reverse();
                self.backups = backups;
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
    }

    fn load_import_for(&mut self, tool: ToolId, window: &mut Window, cx: &mut Context<Self>)
    {
        self.import = None;
        self.import_gen = self.import_gen.wrapping_add(1);
        let gen = self.import_gen;
        if self.fatal.is_some() {
            self.import_loading = false;
            self.import_task = None;
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            self.import_loading = false;
            self.import_task = None;
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            self.import_loading = false;
            self.import_task = None;
            return;
        };

        self.import_loading = true;
        let config_snapshot = self.config.clone();
        self.import_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let target_id = target_id.clone();
                    async move { service.import_preview(&config_snapshot, &target_id, tool) }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.import_gen != gen || this.selected_target.as_deref() != Some(target_id.as_str()) {
                    return;
                }
                this.import_loading = false;
                match result {
                    Ok(preview) => {
                        let suggested = preview.suggested_name.clone();
                        let name = make_input(window, cx, &suggested, i18n::text(this.language(), "import.name"), false);
                        this.import = Some(ImportState {
                            target_id,
                            tool,
                            preview,
                            name,
                            import_secret: true,
                            error: None,
                        });
                    }
                    Err(error) => {
                        let message = i18n::localized_error(this.language(), &error);
                        this.fail(message, cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn apply_tool(&mut self, tool: ToolId, force: bool, cx: &mut Context<Self>)
    {
        let profile_id = self.current_target().and_then(|target| target.tool(tool).active_profile_id.clone());
        let Some(profile_id) = profile_id else {
            if !self.guard_fatal(cx) {
                let message = format!("{}: {}", tool.display_name(), self.tr("tool.no_profile"));
                self.fail(message, cx);
            }
            cx.notify();
            return;
        };
        self.apply_profile_id(tool, profile_id, force, cx);
    }

    pub(super) fn apply_profile_id(&mut self, tool: ToolId, profile_id: String, force: bool, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        match service.apply_profile(&mut self.config, &target_id, tool, &profile_id, ApplyOptions { force_override: force }) {
            Ok(outcome) => {
                self.info(self.format_applied_message(tool, "message.applied", &outcome.warnings), cx);
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
        self.refresh_statuses(cx);
        cx.notify();
    }

    pub(super) fn apply_all(&mut self, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        let results = service.apply_all_for_target(&mut self.config, &target_id, ApplyOptions::default());
        let mut succeeded = 0;
        let mut errors = Vec::new();
        let mut warnings = Vec::new();
        let language = self.language();
        for item in results {
            match item.result {
                Ok(outcome) => {
                    succeeded += 1;
                    for warning in outcome.warnings {
                        warnings.push(format!("{}: {}", item.tool.display_name(), i18n::localize_runtime_text(language, &warning)));
                    }
                }
                Err(error) => errors.push(format!("{}: {}", item.tool.display_name(), i18n::localized_error(language, &error))),
            }
        }
        self.refresh_statuses(cx);
        if errors.is_empty() {
            let mut text = format!("{} ({succeeded})", self.tr("message.applied_all"));
            if !warnings.is_empty() {
                text.push_str(" — ");
                text.push_str(&warnings.join("; "));
            }
            self.info(text, cx);
        } else {
            self.fail(format!("{}{}", self.tr("message.applied_all_errors"), errors.join("; ")), cx);
        }
        cx.notify();
    }

    fn format_applied_message(&self, tool: ToolId, message_key: &str, warnings: &[String]) -> String
    {
        let language = self.language();
        let mut text = format!("{} {}", tool.display_name(), self.tr(message_key));
        if !warnings.is_empty() {
            let localized: Vec<String> = warnings.iter().map(|w| i18n::localize_runtime_text(language, w)).collect();
            text.push_str(" — ");
            text.push_str(&localized.join("; "));
        }
        text
    }

    fn activate_profile(&mut self, tool: ToolId, profile_id: String, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        match service.set_active_profile(&mut self.config, &target_id, tool, &profile_id) {
            Ok(()) => {
                match service.apply_profile(&mut self.config, &target_id, tool, &profile_id, ApplyOptions::default()) {
                    Ok(outcome) => {
                        self.info(self.format_applied_message(tool, "message.activated", &outcome.warnings), cx);
                    }
                    Err(error) => {
                        let message = format!("{}{}", self.tr("message.activated_apply_failed"), i18n::localized_error(self.language(), &error));
                        self.fail(message, cx);
                    }
                }
                self.refresh_statuses(cx);
                self.load_editor_state(tool, Some(profile_id), window, cx);
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
        cx.notify();
    }

    fn open_new_profile(&mut self, tool: ToolId, window: &mut Window, cx: &mut Context<Self>)
    {
        self.cancel_tab_loads();
        self.load_editor_state(tool, None, window, cx);
        self.panel = Panel::Workbench {
            tool,
            tab: WorkbenchTab::Profiles,
        };
        cx.notify();
    }

    pub(super) fn save_editor(&mut self, apply: bool, force: bool, window: &mut Window, cx: &mut Context<Self>) -> bool
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return false;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return false;
        };
        let Some(editor) = &self.editor else {
            return false;
        };
        let tool = editor.tool;
        let profile_id = editor.profile_id.clone();
        let mode = editor.mode;
        let wire = editor.wire;
        let claude_1m = editor.claude_1m;
        let editor_inputs = editor.inputs.clone();
        let name = editor_inputs.name.read(cx).value().to_string();
        let url = editor_inputs.url.read(cx).value().to_string();
        let key = editor_inputs.key.read(cx).value().to_string();
        let model = compose_claude_model(&editor_inputs.model.read(cx).value(), claude_1m.model);
        let opus = compose_claude_model(&editor_inputs.opus.read(cx).value(), claude_1m.opus);
        let sonnet = compose_claude_model(&editor_inputs.sonnet.read(cx).value(), claude_1m.sonnet);
        let haiku = compose_claude_model(&editor_inputs.haiku.read(cx).value(), claude_1m.haiku);
        let fable = compose_claude_model(&editor_inputs.fable.read(cx).value(), claude_1m.fable);
        let subagent = compose_claude_model(&editor_inputs.subagent.read(cx).value(), claude_1m.subagent);

        let catalog = if tool == ToolId::Codex && mode == ProfileMode::ThirdParty {
            match editor.catalog.to_catalog(self.language(), cx) {
                Ok(catalog) => catalog,
                Err(message) => {
                    self.editor_error(message, cx);
                    cx.notify();
                    return false;
                }
            }
        } else {
            None
        };

        let existing = profile_id.as_ref().and_then(|id| {
            self.current_target()
                .and_then(|target| target.tool(tool).profiles.iter().find(|profile| &profile.id == id))
                .cloned()
        });
        let prev_ag_extra = existing.as_ref().and_then(|p| p.antigravity.as_ref()).map(|s| s.extra.clone()).unwrap_or_default();
        let prev_cdx_extra = existing.as_ref().and_then(|p| p.codex.as_ref()).map(|s| s.extra.clone()).unwrap_or_default();
        let prev_cl_extra = existing.as_ref().and_then(|p| p.claude.as_ref()).map(|s| s.extra.clone()).unwrap_or_default();
        let mut profile = existing.unwrap_or_else(|| blank_profile(tool, name.clone(), mode));
        profile.name = name;
        profile.mode = mode;
        profile.credential_ref = if mode == ProfileMode::ThirdParty { profile.credential_ref.take() } else { None };
        match (tool, mode) {
            (ToolId::Antigravity, ProfileMode::ThirdParty) => {
                profile.antigravity = Some(AntigravityProfile {
                    url,
                    wire_protocol: wire,
                    extra: prev_ag_extra,
                });
                profile.codex = None;
                profile.claude = None;
            }
            (ToolId::Codex, ProfileMode::ThirdParty) => {
                profile.codex = Some(CodexProfile {
                    base_url: url,
                    catalog,
                    extra: prev_cdx_extra,
                });
                profile.antigravity = None;
                profile.claude = None;
            }
            (ToolId::ClaudeCode, ProfileMode::ThirdParty) => {
                profile.claude = Some(ClaudeProfile {
                    base_url: url,
                    model,
                    opus_model: opus,
                    sonnet_model: sonnet,
                    haiku_model: haiku,
                    fable_model: fable,
                    subagent_model: subagent,
                    extra: prev_cl_extra,
                });
                profile.antigravity = None;
                profile.codex = None;
            }
            (_, ProfileMode::Official) => {
                profile.antigravity = None;
                profile.codex = None;
                profile.claude = None;
            }
        }

        let target_id = match &self.selected_target {
            Some(target_id) => target_id.clone(),
            None => return false,
        };
        let (is_first_profile, is_currently_active) = self
            .current_target()
            .map(|target| {
                let ts = target.tool(tool);
                (ts.profiles.is_empty(), ts.active_profile_id.as_deref() == Some(profile.id.as_str()))
            })
            .unwrap_or((true, false));
        let make_active = apply || is_first_profile || is_currently_active;

        let saved = match service.save_profile(&mut self.config, &target_id, tool, profile, make_active) {
            Ok(saved) => saved,
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.editor_error(message, cx);
                cx.notify();
                return false;
            }
        };

        if let Some(editor) = &mut self.editor {
            editor.profile_id = Some(saved.id.clone());
        }

        let mut new_key_saved = false;
        let trimmed_key = key.trim();
        if mode == ProfileMode::ThirdParty && !trimmed_key.is_empty() && trimmed_key != SAVED_KEY_MASK {
            if let Err(error) = service.set_secret(&self.config, &target_id, tool, &saved.id, trimmed_key) {
                let message = i18n::localized_error(self.language(), &error);
                self.editor_error(message, cx);
                self.refresh_statuses(cx);
                cx.notify();
                return false;
            }
            editor_inputs.key.update(cx, |state, cx| state.set_value(SAVED_KEY_MASK, window, cx));
            new_key_saved = true;
        } else if mode == ProfileMode::Official {
            editor_inputs.key.update(cx, |state, cx| state.set_value("", window, cx));
        }

        if tool == ToolId::ClaudeCode {
            let claude = saved.claude.as_ref();
            let (m_val, m_1m) = split_claude_1m_suffix(claude.and_then(|s| s.model.as_deref()));
            let (o_val, o_1m) = split_claude_1m_suffix(claude.and_then(|s| s.opus_model.as_deref()));
            let (s_val, s_1m) = split_claude_1m_suffix(claude.and_then(|s| s.sonnet_model.as_deref()));
            let (h_val, h_1m) = split_claude_1m_suffix(claude.and_then(|s| s.haiku_model.as_deref()));
            let (f_val, f_1m) = split_claude_1m_suffix(claude.and_then(|s| s.fable_model.as_deref()));
            let (sub_val, sub_1m) = split_claude_1m_suffix(claude.and_then(|s| s.subagent_model.as_deref()));
            editor_inputs.model.update(cx, |st, cx| st.set_value(m_val, window, cx));
            editor_inputs.opus.update(cx, |st, cx| st.set_value(o_val, window, cx));
            editor_inputs.sonnet.update(cx, |st, cx| st.set_value(s_val, window, cx));
            editor_inputs.haiku.update(cx, |st, cx| st.set_value(h_val, window, cx));
            editor_inputs.fable.update(cx, |st, cx| st.set_value(f_val, window, cx));
            editor_inputs.subagent.update(cx, |st, cx| st.set_value(sub_val, window, cx));
            if let Some(editor) = &mut self.editor {
                editor.claude_1m = ClaudeContext1m {
                    model: m_1m,
                    opus: o_1m,
                    sonnet: s_1m,
                    haiku: h_1m,
                    fable: f_1m,
                    subagent: sub_1m,
                };
            }
        }

        if let Some(editor) = &mut self.editor {
            if new_key_saved {
                editor.has_saved_key = true;
            } else if mode == ProfileMode::Official {
                editor.has_saved_key = false;
            }
            editor.error = None;
            editor.confirm_delete = false;
            editor.catalog.error = None;
            editor.baseline = editor.snapshot(cx);
        }

        if apply {
            match service.apply_profile(&mut self.config, &target_id, tool, &saved.id, ApplyOptions { force_override: force }) {
                Ok(outcome) => {
                    self.info(self.format_applied_message(tool, "message.applied", &outcome.warnings), cx);
                }
                Err(error) => {
                    let message = i18n::localized_error(self.language(), &error);
                    self.fail(message, cx);
                }
            }
        } else {
            self.info(format!("{} {}", tool.display_name(), self.tr("message.saved")), cx);
        }
        self.refresh_statuses(cx);
        cx.notify();
        true
    }

    pub(super) fn clear_editor_secret(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(editor) = &self.editor else {
            return;
        };
        let Some(profile_id) = editor.profile_id.clone() else {
            return;
        };
        let tool = editor.tool;
        let key_entity = editor.inputs.key.clone();
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        match service.delete_secret(&self.config, &target_id, tool, &profile_id) {
            Ok(()) => {
                key_entity.update(cx, |state, cx| state.set_value("", window, cx));
                if let Some(editor) = &mut self.editor {
                    editor.has_saved_key = false;
                }
                self.refresh_statuses(cx);
                self.info(self.tr("message.key_cleared").to_owned(), cx);
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.editor_error(message, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn preview_editor(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let Some(editor) = &self.editor else {
            return;
        };
        let tool = editor.tool;
        if editor.profile_id.is_none() || self.is_editor_dirty(cx) {
            self.editor_error(self.tr("editor.preview_needs_save").to_owned(), cx);
            cx.notify();
            return;
        }
        self.open_workbench(tool, WorkbenchTab::Preview, None, false, window, cx);
    }

    pub(super) fn delete_editor_profile(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(editor) = &mut self.editor else {
            return;
        };
        if !editor.confirm_delete {
            editor.confirm_delete = true;
            cx.notify();
            return;
        }
        let tool = editor.tool;
        let Some(profile_id) = editor.profile_id.clone() else {
            self.load_editor_state(tool, None, window, cx);
            cx.notify();
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        match service.delete_profile(&mut self.config, &target_id, tool, &profile_id) {
            Ok(()) => {
                self.refresh_statuses(cx);
                let next_active = self.current_target().and_then(|t| t.tool(tool).active_profile_id.clone());
                self.load_editor_state(tool, next_active, window, cx);
                self.info(self.tr("message.deleted").to_owned(), cx);
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.editor_error(message, cx);
            }
        }
        cx.notify();
    }

    fn editor_error(&mut self, message: String, cx: &mut Context<Self>)
    {
        if let Some(editor) = &mut self.editor {
            editor.error = Some(message);
        } else {
            self.fail(message, cx);
        }
    }

    pub(super) fn restore_backup(&mut self, tool: ToolId, backup_id: &str, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        if self.pending_restore.as_deref() != Some(backup_id) {
            self.pending_restore = Some(backup_id.to_owned());
            cx.notify();
            return;
        }
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        match service.restore_backup(&mut self.config, &target_id, tool, backup_id) {
            Ok(_) => {
                self.pending_restore = None;
                self.refresh_statuses(cx);
                self.load_backups_for(tool, cx);
                self.info(self.tr("backups.restored").to_owned(), cx);
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_backup_lock(&mut self, tool: ToolId, backup_id: &str, locked: bool, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(target_id) = self.selected_target.clone() else {
            return;
        };
        match service.set_backup_locked(&target_id, tool, backup_id, locked) {
            Ok(_) => self.load_backups_for(tool, cx),
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
        cx.notify();
    }

    fn confirm_import(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let Some(import) = &self.import else {
            return;
        };
        let target_id = import.target_id.clone();
        let tool = import.tool;
        let import_secret = import.import_secret;
        let name = import.name.read(cx).value().to_string();
        match service.import_profile(&mut self.config, &target_id, tool, &name, import_secret) {
            Ok(profile) => {
                self.import = None;
                self.refresh_statuses(cx);
                self.open_workbench(tool, WorkbenchTab::Profiles, Some(profile.id), true, window, cx);
                self.info(self.tr("message.imported").to_owned(), cx);
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                if let Some(import) = &mut self.import {
                    import.error = Some(message);
                } else {
                    self.fail(message, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn update_ui(&mut self, update: impl FnOnce(&mut UiSettings), window: &mut Window, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        let prev_titlebar = self.config.ui.linux_titlebar;
        let prev_lang = self.config.ui.language;
        let mut next = self.config.ui.clone();
        update(&mut next);
        match service.set_ui_preferences(&mut self.config, next) {
            Ok(()) => {
                self.sync_visual_theme(window, cx);
                #[cfg(target_os = "linux")]
                if self.config.ui.linux_titlebar != prev_titlebar {
                    window.request_decorations(chrome::preferred_linux_decorations(self.config.ui.linux_titlebar));
                }
                #[cfg(not(target_os = "linux"))]
                let _ = prev_titlebar;

                if self.config.ui.language != prev_lang {
                    if !self.is_editor_dirty(cx) {
                        if let Some((tool, profile_id)) = self.editor.as_ref().map(|e| (e.tool, e.profile_id.clone())) {
                            self.load_editor_state(tool, profile_id, window, cx);
                        }
                    }
                    let placeholder = i18n::text(self.language(), "import.name");
                    if let Some(current_name) = self.import.as_ref().map(|i| i.name.read(cx).value().to_string()) {
                        let refreshed = make_input(window, cx, &current_name, placeholder, false);
                        if let Some(import) = &mut self.import {
                            import.name = refreshed;
                        }
                    }
                }
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn probe_credentials(&mut self, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        match service.probe_credentials() {
            Ok(()) => self.info(self.tr("message.credentials_ok").to_owned(), cx),
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn export_diagnostics(&mut self, cx: &mut Context<Self>)
    {
        if self.guard_fatal(cx) {
            cx.notify();
            return;
        }
        let Some(service) = self.service.as_ref().cloned() else {
            return;
        };
        match service.export_diagnostics(&self.config) {
            Ok(path) => {
                let message = format!("{}{}", self.tr("message.diagnostics"), path.display());
                self.info(message, cx);
            }
            Err(error) => {
                let message = i18n::localized_error(self.language(), &error);
                self.fail(message, cx);
            }
        }
        cx.notify();
    }

    fn dismiss_message(&mut self)
    {
        self.message = None;
        self.message_timer = None;
    }

    fn show_message(&mut self, text: String, error: bool, cx: &mut Context<Self>)
    {
        self.message_seq = self.message_seq.wrapping_add(1);
        let id = self.message_seq;
        self.message = Some(Message { id, text, error });
        let duration = if error { TOAST_ERROR_DURATION } else { TOAST_INFO_DURATION };
        self.message_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            _ = this.update(cx, |this, cx| {
                if this.message.as_ref().is_some_and(|message| message.id == id) {
                    this.dismiss_message();
                    cx.notify();
                }
            });
        }));
    }

    fn info(&mut self, text: String, cx: &mut Context<Self>)
    {
        self.show_message(text, false, cx);
    }

    fn fail(&mut self, text: String, cx: &mut Context<Self>)
    {
        self.show_message(text, true, cx);
    }

    fn render_main(&mut self, cx: &mut Context<Self>) -> AnyElement
    {
        match self.panel {
            Panel::Overview => self.render_overview(cx),
            Panel::Workbench { tool, tab } => self.render_workbench(tool, tab, cx),
            Panel::Settings => self.render_settings(cx),
        }
    }

    fn render_unsaved_modal(&self, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let backdrop = if p.light {
            hsla(220. / 360., 0.20, 0.15, 0.28)
        } else {
            hsla(224. / 360., 0.40, 0.04, 0.56)
        };

        div()
            .id("unsaved-modal-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(
                glass_card_elevated(div().w(px(440.)).max_w(px(480.)).p_5().flex().flex_col().gap_4().border_color(p.border_strong), p)
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2p5()
                            .child(div().flex_shrink_0().mt_0p5().child(icons::icon(IconName::TriangleAlert, 16., p.warning)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(self.tr("editor.unsaved_title")))
                                    .child(div().text_xs().text_color(p.muted).whitespace_normal().child(self.tr("editor.unsaved_body"))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                glass_pill_button("unsaved-keep", p, PillVariant::Glass, false)
                                    .child(self.tr("editor.unsaved_keep"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pending_nav = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                glass_pill_button("unsaved-discard", p, PillVariant::Danger, false)
                                    .child(self.tr("editor.unsaved_discard"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(nav) = this.pending_nav.take() {
                                            this.execute_navigation(nav, window, cx);
                                        }
                                    })),
                            )
                            .child(
                                glass_pill_button("unsaved-save-leave", p, PillVariant::Primary, false)
                                    .child(self.tr("editor.unsaved_save_leave"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.save_editor(false, false, window, cx) {
                                            if let Some(nav) = this.pending_nav.take() {
                                                this.execute_navigation(nav, window, cx);
                                            }
                                        } else {
                                            this.pending_nav = None;
                                            cx.notify();
                                        }
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_toast(&mut self, message: Message, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let border = if message.error { p.danger } else { p.success };
        div()
            .absolute()
            .bottom_5()
            .right_5()
            .max_w(px(460.))
            .child(
                glass_card_elevated(div().max_w(px(460.)).overflow_hidden().p_3p5().border_color(border), p)
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .mt_0p5()
                                    .child(icons::icon(if message.error { IconName::CircleX } else { IconName::CircleCheck }, 15., border)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .max_w(px(370.))
                                    .text_xs()
                                    .whitespace_normal()
                                    .text_color(if message.error { p.danger } else { p.text })
                                    .child(message.text),
                            ),
                    )
                    .child(
                        glass_pill_button("dismiss-message", p, PillVariant::Ghost, false)
                            .flex_shrink_0()
                            .px_1p5()
                            .py_0p5()
                            .child(icons::icon(IconName::Close, 12., p.muted))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismiss_message();
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn empty_state(&self, title: &str, detail: &str) -> AnyElement
    {
        let p = self.palette();
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .p_8()
            .w_full()
            .h_full()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title.to_owned()))
            .child(div().text_sm().text_color(p.muted).child(detail.to_owned()))
            .into_any_element()
    }

    pub(super) fn form_label(&self, label: &str, p: Palette) -> AnyElement
    {
        div().text_xs().text_color(p.muted).child(label.to_owned()).into_any_element()
    }

    pub(super) fn form_field(&self, label: &str, input: &Entity<InputState>, p: Palette) -> AnyElement
    {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.form_label(label, p))
            .child(Input::new(input).w_full())
            .into_any_element()
    }
}

impl EditorInputs
{
    fn new(window: &mut Window, cx: &mut Context<AkmuxApp>, language: Language, profile: &Profile, initial_key: &str) -> (Self, ClaudeContext1m)
    {
        let url = if let Some(ag) = &profile.antigravity {
            ag.url.clone()
        } else if let Some(cdx) = &profile.codex {
            cdx.base_url.clone()
        } else if let Some(cl) = &profile.claude {
            cl.base_url.clone()
        } else {
            String::new()
        };
        let claude = profile.claude.as_ref();
        let (model_val, model_1m) = split_claude_1m_suffix(claude.and_then(|s| s.model.as_deref()));
        let (opus_val, opus_1m) = split_claude_1m_suffix(claude.and_then(|s| s.opus_model.as_deref()));
        let (sonnet_val, sonnet_1m) = split_claude_1m_suffix(claude.and_then(|s| s.sonnet_model.as_deref()));
        let (haiku_val, haiku_1m) = split_claude_1m_suffix(claude.and_then(|s| s.haiku_model.as_deref()));
        let (fable_val, fable_1m) = split_claude_1m_suffix(claude.and_then(|s| s.fable_model.as_deref()));
        let (subagent_val, subagent_1m) = split_claude_1m_suffix(claude.and_then(|s| s.subagent_model.as_deref()));

        let inputs = Self {
            name: make_input(window, cx, &profile.name, i18n::text(language, "editor.name"), false),
            url: make_input(window, cx, &url, "https://…", false),
            key: make_input(window, cx, initial_key, i18n::text(language, "editor.key_placeholder"), true),
            model: make_input(window, cx, &model_val, "ANTHROPIC_MODEL", false),
            opus: make_input(window, cx, &opus_val, "ANTHROPIC_DEFAULT_OPUS_MODEL", false),
            sonnet: make_input(window, cx, &sonnet_val, "ANTHROPIC_DEFAULT_SONNET_MODEL", false),
            haiku: make_input(window, cx, &haiku_val, "ANTHROPIC_DEFAULT_HAIKU_MODEL", false),
            fable: make_input(window, cx, &fable_val, "ANTHROPIC_DEFAULT_FABLE_MODEL", false),
            subagent: make_input(window, cx, &subagent_val, "CLAUDE_CODE_SUBAGENT_MODEL", false),
        };
        let context_1m = ClaudeContext1m {
            model: model_1m,
            opus: opus_1m,
            sonnet: sonnet_1m,
            haiku: haiku_1m,
            fable: fable_1m,
            subagent: subagent_1m,
        };
        (inputs, context_1m)
    }
}

impl EditorSnapshot
{
    fn capture(mode: ProfileMode, wire: WireProtocol, inputs: &EditorInputs, claude_1m: ClaudeContext1m, catalog: &CatalogEditorState, cx: &App) -> Self
    {
        Self {
            mode,
            wire,
            name: inputs.name.read(cx).value().to_string(),
            url: inputs.url.read(cx).value().to_string(),
            model: inputs.model.read(cx).value().to_string(),
            opus: inputs.opus.read(cx).value().to_string(),
            sonnet: inputs.sonnet.read(cx).value().to_string(),
            haiku: inputs.haiku.read(cx).value().to_string(),
            fable: inputs.fable.read(cx).value().to_string(),
            subagent: inputs.subagent.read(cx).value().to_string(),
            claude_1m,
            catalog: catalog.snapshot(cx),
        }
    }
}

impl EditorState
{
    pub(super) fn snapshot(&self, cx: &App) -> EditorSnapshot
    {
        EditorSnapshot::capture(self.mode, self.wire, &self.inputs, self.claude_1m, &self.catalog, cx)
    }
}

pub(super) fn make_input(window: &mut Window, cx: &mut Context<AkmuxApp>, value: &str, placeholder: &str, masked: bool) -> Entity<InputState>
{
    let value = value.to_owned();
    let placeholder = SharedString::from(placeholder.to_owned());
    cx.new(move |cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder.clone());
        if !value.is_empty() {
            state = state.default_value(value.clone());
        }
        if masked {
            state = state.masked(true);
        }
        state
    })
}

fn is_light_appearance(appearance: WindowAppearance) -> bool
{
    matches!(appearance, WindowAppearance::Light | WindowAppearance::VibrantLight)
}

pub(super) fn sync_color(palette: Palette, sync: &SyncState) -> Hsla
{
    match sync {
        SyncState::InSync => palette.success,
        SyncState::ExternalManagedConflict { .. } | SyncState::Corrupt { .. } => palette.danger,
        SyncState::OutOfSync { .. } | SyncState::ExternalUnmanagedChange { .. } | SyncState::NativeMissing { .. } | SyncState::Unsupported { .. } => palette.warning,
        SyncState::NotInstalled | SyncState::NeedsAttention { .. } => palette.muted,
        SyncState::NeverApplied => palette.accent,
    }
}

impl Render for AkmuxApp
{
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement
    {
        self.sync_visual_theme(window, cx);
        let p = self.palette();

        #[cfg(target_os = "linux")]
        let linux_chrome = self.resolve_linux_chrome(window, cx);

        #[cfg(target_os = "linux")]
        let (show_brand, has_topbar, left_buttons) = match linux_chrome.mode {
            chrome::LinuxChromeMode::EmbeddedRight => (false, true, None),
            chrome::LinuxChromeMode::EmbeddedLeft => (true, false, Some((linux_chrome.left_buttons.as_slice(), &*window))),
            chrome::LinuxChromeMode::SystemFallback => (true, true, None),
            chrome::LinuxChromeMode::Server => (true, false, None),
        };
        #[cfg(target_os = "windows")]
        let (show_brand, has_topbar) = (false, true);
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        let (show_brand, has_topbar) = (true, false);

        #[cfg(target_os = "linux")]
        let rail = self.render_rail(show_brand, left_buttons, cx);
        #[cfg(not(target_os = "linux"))]
        let rail = self.render_rail(show_brand, cx);

        let main = self.render_main(cx);
        let message = self.message.clone();

        let mut root = div()
            .id("akmux-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(p.text)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if this.pending_nav.is_some() {
                        this.pending_nav = None;
                        cx.notify();
                    } else if this.message.is_some() {
                        this.dismiss_message();
                        cx.notify();
                    } else if this.panel != Panel::Overview {
                        this.request_navigation(PendingNavigation::ToOverview, window, cx);
                    }
                }
            }));

        if let Some(cjk) = &theme::system_font_config().cjk_fallback {
            root.text_style().font_fallbacks = Some(FontFallbacks::from_fonts(vec![cjk.clone()]));
        }

        #[cfg(target_os = "macos")]
        {
            root = root.child(div().absolute().top_0().left_0().right_0().h(px(22.)).window_control_area(WindowControlArea::Drag));
        }

        #[cfg(target_os = "windows")]
        {
            let titlebar = self.render_windows_titlebar(cx);
            root = root.child(titlebar);
        }

        #[cfg(target_os = "linux")]
        {
            match linux_chrome.mode {
                chrome::LinuxChromeMode::EmbeddedLeft => {
                    let drag_strip = div().id("linux-top-drag-strip").absolute().top_0().left_0().right_0().h(px(22.));
                    root = root.child(self.attach_linux_drag(drag_strip, cx));
                }
                chrome::LinuxChromeMode::EmbeddedRight | chrome::LinuxChromeMode::SystemFallback => {
                    root = root.child(self.render_linux_topbar(&linux_chrome, p, window, cx));
                }
                chrome::LinuxChromeMode::Server => {}
            }
        }

        let content_top = if has_topbar { px(4.) } else { px(12.) };

        let has_pending_nav = self.pending_nav.is_some();
        root.child(
            div()
                .relative()
                .flex()
                .flex_1()
                .min_h(px(0.))
                .gap_3()
                .pb_3()
                .px_3()
                .pt(content_top)
                .child(rail)
                .child(div().id("main-scroll").flex_1().h_full().min_w(px(0.)).overflow_y_scroll().child(main)),
        )
        .when(has_pending_nav, |root| root.child(self.render_unsaved_modal(cx)))
        .when_some(message, |root, message| root.child(self.render_toast(message, cx)))
    }
}

pub fn run() -> anyhow::Result<()>
{
    let initial_ui = ConfigStore::open_default().ok().and_then(|s| s.load().ok()).map(|c| c.ui).unwrap_or_default();

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        let base_bounds = Some(WindowBounds::Windowed(Bounds {
            origin: point(px(80.), px(80.)),
            size: size(px(1280.), px(820.)),
        }));
        let min_size = Some(size(px(1020.), px(680.)));
        let background = if initial_ui.reduce_transparency {
            WindowBackgroundAppearance::Opaque
        } else {
            WindowBackgroundAppearance::Blurred
        };

        #[cfg(target_os = "linux")]
        let options = {
            let embedded = initial_ui.linux_titlebar == LinuxTitlebarStyle::Embedded;
            WindowOptions {
                window_bounds: base_bounds,
                window_min_size: min_size,
                window_background: background,
                app_id: Some("akiron-mux".to_owned()),
                titlebar: Some(gpui_kit::TitlebarOptions {
                    title: Some("AkironMux".into()),
                    appears_transparent: embedded,
                    traffic_light_position: None,
                }),
                window_decorations: Some(chrome::preferred_linux_decorations(initial_ui.linux_titlebar)),
                ..Default::default()
            }
        };

        #[cfg(target_os = "macos")]
        let options = WindowOptions {
            window_bounds: base_bounds,
            window_min_size: min_size,
            window_background: background,
            app_id: Some("akiron-mux".to_owned()),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: Some(point(px(38.), px(24.))),
            }),
            app_owns_titlebar_drag: false,
            ..Default::default()
        };

        #[cfg(target_os = "windows")]
        let options = WindowOptions {
            window_bounds: base_bounds,
            window_min_size: min_size,
            window_background: background,
            app_id: Some("akiron-mux".to_owned()),
            ..TitleBar::window_options()
        };

        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        let options = WindowOptions {
            window_bounds: base_bounds,
            window_min_size: min_size,
            window_background: background,
            app_id: Some("akiron-mux".to_owned()),
            ..Default::default()
        };

        if let Err(err) = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| AkmuxApp::new(window, cx))) {
            eprintln!("failed to open AkironMux window: {err:#}");
        }
    });
    Ok(())
}
