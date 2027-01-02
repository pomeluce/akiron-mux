//! `AkironMuxApp::new` entity construction and initial input/font initialization.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use gpui_kit::component::color_picker::ColorPickerState;
use gpui_kit::component::diff::{DiffFile, DiffState};
use gpui_kit::component::input::{EditorState, InputState, TextareaState};
use gpui_kit::component::slider::SliderState;
use gpui_kit::*;

use super::timeline::{ApprovalCardDraft, ComposerHistoryNavigator, QuestionCardDraft};
use super::types::PreservedDesktopSession;
use super::{ActiveOverlay, AkironMuxApp};
use crate::browser_viewport::CdpCanvasViewportBackend;
use crate::client::HostClient;
use crate::i18n;
use crate::state::WorkspaceState;
use crate::theme::{self, NeutralPalette};
use crate::tray::DesktopTrayHandle;

impl AkironMuxApp
{
    pub fn new(client: Arc<dyn HostClient>, window: &mut Window, cx: &mut Context<Self>) -> Self
    {
        let state = WorkspaceState::with_persisted_preferences_deferred(client);
        Self::build_with_state(state, true, window, cx)
    }

    /// Reconstructs the GPUI view from a live session preserved during minimize-to-tray without reconnecting or re-querying (`#27`).
    pub(in crate::ui) fn from_preserved_session(preserved: PreservedDesktopSession, window: &mut Window, cx: &mut Context<Self>) -> Self
    {
        let mut app = Self::build_with_state(preserved.state, false, window, cx);
        app.thread_scroll_positions = preserved.thread_scroll_positions;
        app.expanded_edited_file_cards = preserved.expanded_edited_file_cards;
        app.expanded_user_messages = preserved.expanded_user_messages;
        app.mermaid_source_toggles = preserved.mermaid_source_toggles;
        if let Some(saved) = preserved.active_thread_scroll {
            app.pending_scroll_restore = Some(saved);
            app.scroll_restore_guard_frames = 3;
        }
        if !preserved.composer_text.is_empty() {
            let text = preserved.composer_text;
            app.composer_input.update(cx, |i, cx| i.set_value(text, window, cx));
        }
        app
    }

    fn build_with_state(state: WorkspaceState, bootstrap_hosts: bool, window: &mut Window, cx: &mut Context<Self>) -> Self
    {
        let lang = state.language;
        let focus_handle = cx.focus_handle();
        let browser_focus_handle = cx.focus_handle();
        let terminal_focus_handle = cx.focus_handle();

        let composer_input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder(i18n::text(lang, "composer.placeholder"));
            s.set_auto_grow(2, 8, cx);
            s
        });
        let message_edit_input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder(i18n::text(lang, "timeline.edit_placeholder"));
            s.set_auto_grow(2, 8, cx);
            s
        });
        let question_other_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::pick(lang, "输入自定义回答…", "Type your answer…")));
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "nav.search_placeholder")));
        let inline_name_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "menu.rename")));
        let project_path_input = cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/repository"));
        let project_alias_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "modal.project_alias_label")));
        let project_hook_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "modal.project_hook_label")));
        let worktree_branch_input = cx.new(|cx| InputState::new(window, cx).placeholder("akmux/feature-branch"));
        let model_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "composer.model_filter")));

        let right_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "right.search_placeholder")));
        let side_chat_input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder(i18n::text(lang, "side_chat.placeholder"));
            s.set_auto_grow(2, 6, cx);
            s
        });
        let files_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "inspector.files_search")));
        let commit_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "inspector.commit_placeholder")));
        let review_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "inspector.review_placeholder")));
        let browser_url_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "browser.url_placeholder")));
        let browser_find_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "browser.find_placeholder")));
        let diff_state = cx.new(|cx| DiffState::new(Vec::<DiffFile>::new(), cx));
        let file_preview_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .folding(false)
                .soft_wrap(false)
                .searchable(true)
                .replaceable(false)
                .active_line_only_when_focused(true)
        });

        let automations_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::pick(lang, "搜索定时任务…", "Search scheduled tasks…")));
        let schedule_ui = super::subdomains::ScheduleEditorUi::new(lang, window, cx);
        let marketplace_name_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::pick(lang, "市场显示名称", "Marketplace display name")));
        let marketplace_url_input = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo or https://.../marketplace.json"));

        let ssh_target_input = cx.new(|cx| InputState::new(window, cx).placeholder("user@host or ~/.ssh/config alias"));
        let ssh_bin_input = cx.new(|cx| InputState::new(window, cx).placeholder("akmuxd"));
        let pair_uri_input = cx.new(|cx| InputState::new(window, cx).placeholder("akmux://pair#offer=…"));
        let pair_device_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("AkironMux Desktop"));
        let relay_url_input = cx.new(|cx| InputState::new(window, cx).placeholder("wss://relay.example.com"));

        let browser_ui = super::subdomains::BrowserSettingsUi::new(lang, window, cx);
        let vault_key_input = cx.new(|cx| InputState::new(window, cx).placeholder("Master key (base64)…"));
        let provider_ui = super::subdomains::ProviderWorkbenchUi::new(window, cx);
        let skill_ui = super::subdomains::SkillEditorUi::new(lang, window, cx);

        let default_sessions_placeholder = dirs::data_local_dir()
            .map(|d| d.join("akmux").join("sessions").to_string_lossy().into_owned())
            .unwrap_or_else(|| "~/.local/share/akmux/sessions".into());
        let ws_general_dir_input = cx.new(|cx| InputState::new(window, cx).placeholder(default_sessions_placeholder));
        let ws_wt_prefix_input = cx.new(|cx| InputState::new(window, cx).placeholder("akmux/"));
        let ws_chromium_path_input = cx.new(|cx| InputState::new(window, cx).placeholder("Auto-detect Chromium"));
        let ws_browser_proxy_input = cx.new(|cx| InputState::new(window, cx).placeholder("http://127.0.0.1:7890"));
        let ws_allowed_origin_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://preview.local.test"));
        let ws_push_bridge_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://push-bridge.example.com"));

        let folder_filter_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "folder.filter_placeholder")));
        let dropdown_filter_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "set.app.font_search")));
        let settings_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::pick(lang, "搜索设置…", "Search settings…")));
        let init_contrast = state.preferences.contrast_level as f32;
        let contrast_slider = cx.new(|_| SliderState::new().min(0.).max(100.).step(1.).default_value(init_contrast));
        let init_pal = NeutralPalette::resolve_with_prefs(&state.preferences);
        let bg_color_picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(init_pal.canvas_bg)));
        let fg_color_picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb(init_pal.text_primary)));

        // Enumerate installed system fonts once for Appearance font pickers & Nerd Font resolution (`#13`, `#24`)
        let mut installed_fonts = cx.text_system().all_font_names();
        installed_fonts.sort_by_key(|a| a.to_ascii_lowercase());
        installed_fonts.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let resolved_mono_font = theme::resolve_default_mono_font(&installed_fonts);
        let resolved_cjk_font = theme::resolve_default_cjk_font(&installed_fonts);

        let shortcut_search_input = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(lang, "nav.search")));
        let mcp_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("server-name"));
        let mcp_command_input = cx.new(|cx| InputState::new(window, cx).placeholder("npx / uvx / binary"));
        let mcp_args_input = cx.new(|cx| InputState::new(window, cx).placeholder("-y @modelcontextprotocol/server-filesystem ."));
        let mcp_url_input = cx.new(|cx| InputState::new(window, cx).placeholder("https://mcp.example.com/sse"));
        let review_guidelines_input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder("Focus on security, error handling, and test coverage…");
            s.set_auto_grow(3, 8, cx);
            s
        });
        let review_project_rule_input = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder("Project-specific code review rules, conventions, and focus areas…");
            s.set_auto_grow(3, 10, cx);
            s
        });

        let mut app = Self {
            state,
            tray_handle: DesktopTrayHandle::default(),
            preserved_session_slot: None,
            focus_handle,
            browser_focus_handle,
            terminal_focus_handle,
            active_overlay: ActiveOverlay::None,
            inline_rename_target: None,
            editing_message_target: None,
            _subscriptions: Vec::new(),
            root_entity: None,
            last_theme_state: None,
            last_tray_menu_sig: None,
            last_translucent_sidebar: None,
            is_window_maximized: window.is_maximized(),
            last_language: lang,
            installed_fonts,
            resolved_mono_font,
            resolved_cjk_font,
            anchor_bounds: Arc::new(Mutex::new(HashMap::new())),
            window_bounds: Arc::new(Mutex::new(Bounds::default())),
            dragging_inspector: false,
            dragging_files_splitter: false,
            files_pane_bounds: Arc::new(Mutex::new(None)),
            dragging_diff_splitter: false,
            diff_pane_bounds: Arc::new(Mutex::new(None)),
            diff_tree_width_px: 240.0,
            composer_expanded: false,
            composer_custom_height_px: None,
            dragging_composer_resize: None,
            hovered_context_pill: false,
            shortcut_capturing: false,
            browser_advanced_open: false,
            picker_focused_agent: None,
            picker_focused_model: None,
            picker_orchestrator_slot: 0,
            diff_scope_commits_submenu_open: false,
            trigger_selected_index: 0,
            trigger_last_key: String::new(),
            trigger_dismissed_key: None,
            timeline_scroll_handle: ScrollHandle::new(),
            side_chat_scroll_handle: ScrollHandle::new(),
            terminal_scroll_handle: ScrollHandle::new(),
            files_preview_scroll_handle: ScrollHandle::new(),
            files_tree_scroll_handle: ScrollHandle::new(),
            dragging_scrollbar: None,
            mermaid_source_toggles: std::collections::HashSet::new(),
            mermaid_zoom: 1.0,
            mermaid_lightbox_show_source: false,
            thread_scroll_positions: HashMap::new(),
            pending_scroll_restore: None,
            scroll_restore_guard_frames: 0,
            scroll_to_bottom_settle_frames: 0,
            was_in_workspace: true,
            cached_timeline_key: None,
            cached_timeline_blocks: Vec::new(),
            cached_timeline_anchors: Vec::new(),
            last_timeline_thread_id: None,
            last_timeline_block_count: 0,
            streaming_reveal: crate::streaming_reveal::StreamingRevealState::default(),
            side_chat_streaming_reveal: crate::streaming_reveal::StreamingRevealState::default(),
            timeline_visible_tail_limit: 60,
            timeline_stage_bounds: Arc::new(Mutex::new(None)),
            loading_thread_id: None,
            thread_load_seq: 0,
            host_dispatch: super::host_dispatch::HostRequestDispatcher::default(),
            minimap_hovered_idx: None,
            minimap_rail_bounds: Arc::new(Mutex::new(None)),
            minimap_hover_pos: None,
            minimap_anim_pos: 0.0,
            minimap_anim_intensity: 0.0,
            minimap_last_tick: None,
            hovered_edited_card_turn: None,
            expanded_edited_file_cards: std::collections::HashSet::new(),
            expanded_user_messages: std::collections::HashSet::new(),
            composer_history: ComposerHistoryNavigator::default(),
            next_pty_seq: 1,
            composer_input,
            message_edit_input,
            question_other_input,
            approval_card_draft: ApprovalCardDraft::default(),
            question_card_draft: QuestionCardDraft::default(),
            search_input,
            inline_name_input,
            project_path_input,
            project_alias_input,
            project_hook_input,
            worktree_branch_input,
            model_search_input,
            right_search_input,
            side_chat_input,
            files_search_input,
            commit_input,
            review_input,
            browser_url_input,
            browser_find_input,
            last_synced_browser_url: String::new(),
            diff_state,
            file_preview_editor,
            last_file_preview_code_key: None,
            browser_backend: Arc::new(CdpCanvasViewportBackend),
            browser_canvas_bounds: Arc::new(Mutex::new(None)),
            last_browser_viewport_px: None,
            last_browser_hover_at: None,
            browser_hover_in_flight: false,
            browser_hover_pending_pt: None,
            browser_hover_seq: 0,
            browser_input_queue: std::collections::VecDeque::new(),
            browser_input_in_flight: false,
            last_synced_patch: String::new(),
            last_diff_selected_file: None,
            cached_cef_shm_path: None,
            cached_cef_shm_seq: 0,
            cached_browser_frame_sig: (0, 0),
            cached_browser_render_image: None,
            cached_file_identity: String::new(),
            cached_file_preview_key: String::new(),
            cached_file_image: None,
            cached_file_doc_pages: Vec::new(),
            cached_doc_media: HashMap::new(),
            file_preview_loading_path: None,
            file_preview_load_seq: 0,
            quota_refresh_seq: 0,
            file_image_zoom: 1.0,
            file_xlsx_sheet_idx: 0,
            file_sheet_selected_cell: None,
            automations_search_input,
            automations_tab: 0,
            schedule_ui,
            marketplace_name_input,
            marketplace_url_input,
            connections_add_tab: if cfg!(windows) { 3 } else { 0 },
            ssh_target_input,
            ssh_bin_input,
            pair_uri_input,
            pair_device_name_input,
            relay_url_input,
            browser_ui,
            vault_key_input,
            provider_ui,
            skill_ui,
            ws_general_dir_input,
            ws_wt_prefix_input,
            ws_chromium_path_input,
            ws_browser_proxy_input,
            ws_allowed_origin_input,
            ws_push_bridge_input,
            ws_inputs_synced_host: String::new(),
            folder_filter_input,
            dropdown_filter_input,
            settings_search_input,
            contrast_slider,
            bg_color_picker,
            fg_color_picker,
            shortcut_search_input,
            mcp_name_input,
            mcp_command_input,
            mcp_args_input,
            mcp_url_input,
            mcp_form_agent: AgentKind::Codex,
            mcp_form_transport: McpTransportKind::Stdio,
            review_guidelines_input,
            review_project_rule_input,
            review_rule_project_id: None,
        };
        app.install_input_subscriptions(window, cx);
        app.spawn_background_poller(bootstrap_hosts, cx);
        app.sync_workspace_settings_inputs(window, cx);
        app
    }

    pub(in crate::ui) fn set_root_entity(&mut self, root: WeakEntity<gpui_kit::base::Root>)
    {
        self.root_entity = Some(root);
    }

    pub(in crate::ui) fn set_preserved_session_slot(&mut self, slot: Rc<RefCell<Option<PreservedDesktopSession>>>)
    {
        self.preserved_session_slot = Some(slot);
    }

    /// Snapshots and moves live `WorkspaceState` + UI reading state into the tray slot before window close (`#27`).
    pub(in crate::ui) fn preserve_session_into_slot(&mut self, cx: &App)
    {
        let Some(slot) = self.preserved_session_slot.clone() else {
            return;
        };
        self.capture_active_thread_scroll();
        let active_scroll = self.state.active_thread.as_ref().and_then(|t| self.thread_scroll_positions.get(&t.summary.id).copied());
        let Some(fallback_client) = self.state.active_client().or_else(|| self.state.clients.values().next().cloned()) else {
            return;
        };
        let composer_text = self.composer_input.read(cx).value().to_string();
        let moved_state = std::mem::replace(&mut self.state, WorkspaceState::empty_placeholder(fallback_client));
        let preserved = PreservedDesktopSession {
            state: moved_state,
            thread_scroll_positions: std::mem::take(&mut self.thread_scroll_positions),
            active_thread_scroll: active_scroll,
            expanded_edited_file_cards: std::mem::take(&mut self.expanded_edited_file_cards),
            expanded_user_messages: std::mem::take(&mut self.expanded_user_messages),
            mermaid_source_toggles: std::mem::take(&mut self.mermaid_source_toggles),
            composer_text,
        };
        *slot.borrow_mut() = Some(preserved);
    }
}
