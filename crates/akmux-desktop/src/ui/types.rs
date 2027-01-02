//! Core desktop UI state types and `AkironMuxApp` entity definition.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use akmux_protocol::*;
use gpui_kit::component::color_picker::ColorPickerState;
use gpui_kit::component::diff::DiffState;
use gpui_kit::component::input::{EditorState, InputState, TextareaState};
use gpui_kit::component::slider::SliderState;
use gpui_kit::*;

pub use super::overlay_types::ActiveOverlay;
use super::subdomains::{BrowserSettingsUi, ProviderWorkbenchUi, ScheduleEditorUi, SkillEditorUi};
use super::timeline::{ApprovalCardDraft, ComposerHistoryNavigator, QuestionCardDraft};
use crate::browser_viewport::BrowserViewportBackend;
use crate::i18n;
use crate::preferences::{ActivityDisplayMode, CodeBlockTheme, WindowsBackdropMaterial};
use crate::state::WorkspaceState;
use crate::timeline_model::{TimelineDisplayBlock, TimelineUserAnchor};
use crate::tray::DesktopTrayHandle;

/// Saved scroll offset per thread so returning from Settings, Automations, or another thread restores exact position (`#12`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SavedThreadScroll
{
    pub offset_y: f32,
    pub pinned_to_bottom: bool,
}

/// Decoded high-fidelity rendered document page cached on the desktop UI (`#39`).
#[derive(Clone)]
pub(in crate::ui) struct CachedDocPage
{
    pub page_number: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub image: Arc<Image>,
}

/// Live desktop session snapshot preserved across tray hide/reopen on platforms that close the native window (`#27`).
pub(in crate::ui) struct PreservedDesktopSession
{
    pub state: WorkspaceState,
    pub thread_scroll_positions: HashMap<ThreadId, SavedThreadScroll>,
    pub active_thread_scroll: Option<SavedThreadScroll>,
    pub expanded_edited_file_cards: HashSet<String>,
    pub expanded_user_messages: HashSet<String>,
    pub mermaid_source_toggles: HashSet<u64>,
    pub composer_text: String,
}

/// Target for true in-place inline renaming (zero modal popup, `#1`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineRenameTarget
{
    SidebarGroup(String),
    SidebarThread(String),
    TopThreadTitle(String),
}

pub(in crate::ui) type ThemeSyncKey = (bool, CodeBlockTheme, bool, u32, u32, u8, String, String, u32);
pub(in crate::ui) type TimelineBlocksCacheKey = (String, u64, u64, ActivityDisplayMode, i18n::Language);
pub(in crate::ui) type FilePreviewCodeKey = (String, u64, u32, u64, String);

pub struct AkironMuxApp
{
    pub(in crate::ui) state: WorkspaceState,
    pub(in crate::ui) tray_handle: DesktopTrayHandle,
    pub(in crate::ui) preserved_session_slot: Option<Rc<RefCell<Option<PreservedDesktopSession>>>>,
    pub(in crate::ui) focus_handle: FocusHandle,
    pub(in crate::ui) browser_focus_handle: FocusHandle,
    pub(in crate::ui) terminal_focus_handle: FocusHandle,
    pub(in crate::ui) active_overlay: ActiveOverlay,
    /// Active in-place inline rename target (sidebar group/thread or top thread header, `#1`).
    pub(in crate::ui) inline_rename_target: Option<InlineRenameTarget>,
    /// Active inline edit target `(thread_id, turn_id)` for ChatGPT-style edit & resend branching.
    pub(in crate::ui) editing_message_target: Option<(ThreadId, TurnId)>,
    pub(in crate::ui) _subscriptions: Vec<Subscription>,

    // Theme synchronization cache & system font catalog (`D1`, `D11`, `#13`, `#24`, `#30`)
    pub(in crate::ui) root_entity: Option<WeakEntity<gpui_kit::base::Root>>,
    pub(in crate::ui) last_theme_state: Option<ThemeSyncKey>,
    pub(in crate::ui) last_tray_menu_sig: Option<u64>,
    pub(in crate::ui) last_translucent_sidebar: Option<(bool, WindowsBackdropMaterial, bool)>,
    pub(in crate::ui) is_window_maximized: bool,
    pub(in crate::ui) last_language: i18n::Language,
    pub(in crate::ui) installed_fonts: Vec<String>,
    pub(in crate::ui) resolved_mono_font: String,
    pub(in crate::ui) resolved_cjk_font: Option<String>,

    // Anchored popover bounds & window metrics (`D3`, `D8`, `D10`, `#18`)
    pub(in crate::ui) anchor_bounds: Arc<Mutex<HashMap<String, Bounds<Pixels>>>>,
    pub(in crate::ui) window_bounds: Arc<Mutex<Bounds<Pixels>>>,
    pub(in crate::ui) dragging_inspector: bool,
    pub(in crate::ui) dragging_files_splitter: bool,
    pub(in crate::ui) files_pane_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub(in crate::ui) dragging_diff_splitter: bool,
    pub(in crate::ui) diff_pane_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub(in crate::ui) diff_tree_width_px: f32,
    pub(in crate::ui) composer_expanded: bool,
    pub(in crate::ui) composer_custom_height_px: Option<f32>,
    pub(in crate::ui) dragging_composer_resize: Option<(f32, f32)>,
    pub(in crate::ui) hovered_context_pill: bool,
    pub(in crate::ui) shortcut_capturing: bool,
    pub(in crate::ui) browser_advanced_open: bool,

    // Cascading 3-level Agent → Model → Tier picker focused state (`#2`, `#4`)
    pub(in crate::ui) picker_focused_agent: Option<AgentKind>,
    pub(in crate::ui) picker_focused_model: Option<String>,
    /// Active Orchestrator slot in Antigravity picker (`0 = Planner`, `1 = Executor`).
    pub(in crate::ui) picker_orchestrator_slot: u8,
    /// Diff scope dropdown submenu toggle for `Committed` commit history (`#20`).
    pub(in crate::ui) diff_scope_commits_submenu_open: bool,

    // Composer multi-trigger keyboard navigation (`D4`)
    pub(in crate::ui) trigger_selected_index: usize,
    pub(in crate::ui) trigger_last_key: String,
    pub(in crate::ui) trigger_dismissed_key: Option<String>,

    // Timeline scroll memory (`#12`), memoized blocks (`#11`), & wave minimap (`#5`)
    pub(in crate::ui) timeline_scroll_handle: ScrollHandle,
    pub(in crate::ui) side_chat_scroll_handle: ScrollHandle,
    pub(in crate::ui) terminal_scroll_handle: ScrollHandle,
    pub(in crate::ui) files_preview_scroll_handle: ScrollHandle,
    pub(in crate::ui) files_tree_scroll_handle: ScrollHandle,
    pub(in crate::ui) dragging_scrollbar: Option<(&'static str, f32, f32)>,
    pub(in crate::ui) mermaid_source_toggles: std::collections::HashSet<u64>,
    pub(in crate::ui) mermaid_zoom: f32,
    pub(in crate::ui) mermaid_lightbox_show_source: bool,
    pub(in crate::ui) thread_scroll_positions: HashMap<ThreadId, SavedThreadScroll>,
    pub(in crate::ui) pending_scroll_restore: Option<SavedThreadScroll>,
    pub(in crate::ui) scroll_restore_guard_frames: u8,
    pub(in crate::ui) scroll_to_bottom_settle_frames: u8,
    pub(in crate::ui) was_in_workspace: bool,
    pub(in crate::ui) cached_timeline_key: Option<TimelineBlocksCacheKey>,
    pub(in crate::ui) cached_timeline_blocks: Vec<TimelineDisplayBlock>,
    pub(in crate::ui) cached_timeline_anchors: Vec<TimelineUserAnchor>,
    pub(in crate::ui) last_timeline_thread_id: Option<ThreadId>,
    pub(in crate::ui) last_timeline_block_count: usize,
    pub(in crate::ui) streaming_reveal: crate::streaming_reveal::StreamingRevealState,
    pub(in crate::ui) side_chat_streaming_reveal: crate::streaming_reveal::StreamingRevealState,
    pub(in crate::ui) timeline_visible_tail_limit: usize,
    pub(in crate::ui) timeline_stage_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub(in crate::ui) loading_thread_id: Option<ThreadId>,
    pub(in crate::ui) thread_load_seq: u64,
    pub(in crate::ui) host_dispatch: super::host_dispatch::HostRequestDispatcher,
    pub(in crate::ui) minimap_hovered_idx: Option<usize>,
    pub(in crate::ui) minimap_rail_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub(in crate::ui) minimap_hover_pos: Option<f32>,
    pub(in crate::ui) minimap_anim_pos: f32,
    pub(in crate::ui) minimap_anim_intensity: f32,
    pub(in crate::ui) minimap_last_tick: Option<std::time::Instant>,
    pub(in crate::ui) hovered_edited_card_turn: Option<String>,
    /// Turn IDs whose Edited Files card is currently expanded past the collapsed preview cap (`#2`).
    pub(in crate::ui) expanded_edited_file_cards: std::collections::HashSet<String>,
    /// User message keys (`"{thread_id}:{item_id}"`) currently expanded past the collapsed line cap (`#3`).
    pub(in crate::ui) expanded_user_messages: std::collections::HashSet<String>,
    /// Empty-composer Up/Down prompt history navigator (`#4`).
    pub(in crate::ui) composer_history: ComposerHistoryNavigator,

    // Right Sidebar interactive Host PTY Terminal tab counter (`2c`, `#10`)
    pub(in crate::ui) next_pty_seq: u64,

    // Core workspace inputs
    pub(in crate::ui) composer_input: Entity<TextareaState>,
    pub(in crate::ui) message_edit_input: Entity<TextareaState>,
    pub(in crate::ui) question_other_input: Entity<InputState>,
    pub(in crate::ui) approval_card_draft: ApprovalCardDraft,
    pub(in crate::ui) question_card_draft: QuestionCardDraft,
    pub(in crate::ui) search_input: Entity<InputState>,
    pub(in crate::ui) inline_name_input: Entity<InputState>,
    pub(in crate::ui) project_path_input: Entity<InputState>,
    pub(in crate::ui) project_alias_input: Entity<InputState>,
    pub(in crate::ui) project_hook_input: Entity<InputState>,
    pub(in crate::ui) worktree_branch_input: Entity<InputState>,
    pub(in crate::ui) model_search_input: Entity<InputState>,

    // Inspector & ChatGPT Right Sidebar inputs & state
    pub(in crate::ui) right_search_input: Entity<InputState>,
    pub(in crate::ui) side_chat_input: Entity<TextareaState>,
    pub(in crate::ui) files_search_input: Entity<InputState>,
    pub(in crate::ui) commit_input: Entity<InputState>,
    pub(in crate::ui) review_input: Entity<InputState>,
    pub(in crate::ui) browser_url_input: Entity<InputState>,
    pub(in crate::ui) browser_find_input: Entity<InputState>,
    pub(in crate::ui) last_synced_browser_url: String,
    pub(in crate::ui) diff_state: Entity<DiffState>,
    pub(in crate::ui) file_preview_editor: Entity<EditorState>,
    pub(in crate::ui) last_file_preview_code_key: Option<FilePreviewCodeKey>,
    pub(in crate::ui) browser_backend: Arc<dyn BrowserViewportBackend>,
    pub(in crate::ui) browser_canvas_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub(in crate::ui) last_browser_viewport_px: Option<(u32, u32)>,
    pub(in crate::ui) last_browser_hover_at: Option<std::time::Instant>,
    pub(in crate::ui) browser_hover_in_flight: bool,
    pub(in crate::ui) browser_hover_pending_pt: Option<(f64, f64)>,
    pub(in crate::ui) browser_hover_seq: u64,
    pub(in crate::ui) browser_input_queue: std::collections::VecDeque<BrowserInputEvent>,
    pub(in crate::ui) browser_input_in_flight: bool,
    pub(in crate::ui) last_synced_patch: String,
    pub(in crate::ui) last_diff_selected_file: Option<String>,

    // Decoded GPUI image caches (`#11` zero-flicker RenderImage, `IN-13`, CEF 60 FPS SHM)
    pub(in crate::ui) cached_cef_shm_path: Option<String>,
    pub(in crate::ui) cached_cef_shm_seq: u64,
    pub(in crate::ui) cached_browser_frame_sig: (usize, u64),
    pub(in crate::ui) cached_browser_render_image: Option<Arc<RenderImage>>,
    pub(in crate::ui) cached_file_identity: String,
    pub(in crate::ui) cached_file_preview_key: String,
    pub(in crate::ui) cached_file_image: Option<Arc<Image>>,
    pub(in crate::ui) cached_file_doc_pages: Vec<CachedDocPage>,
    pub(in crate::ui) cached_doc_media: HashMap<String, Arc<Image>>,
    pub(in crate::ui) file_preview_loading_path: Option<String>,
    pub(in crate::ui) file_preview_load_seq: u64,
    pub(in crate::ui) quota_refresh_seq: u64,
    pub(in crate::ui) file_image_zoom: f32,
    pub(in crate::ui) file_xlsx_sheet_idx: usize,
    pub(in crate::ui) file_sheet_selected_cell: Option<(u32, u16)>,

    // Scheduled Tasks dashboard & Create/Edit modal (`#6`, `C4`)
    pub(in crate::ui) automations_search_input: Entity<InputState>,
    pub(in crate::ui) automations_tab: u8,
    pub(in crate::ui) schedule_ui: ScheduleEditorUi,
    pub(in crate::ui) marketplace_name_input: Entity<InputState>,
    pub(in crate::ui) marketplace_url_input: Entity<InputState>,

    // Settings → Hosts & Remote inputs
    pub(in crate::ui) connections_add_tab: u8, // 0=SSH, 1=Pair URI, 2=Mobile QR, 3=WSL
    pub(in crate::ui) ssh_target_input: Entity<InputState>,
    pub(in crate::ui) ssh_bin_input: Entity<InputState>,
    pub(in crate::ui) pair_uri_input: Entity<InputState>,
    pub(in crate::ui) pair_device_name_input: Entity<InputState>,
    pub(in crate::ui) relay_url_input: Entity<InputState>,

    // Cohesive Settings sub-domain modules (`C4`): Browser, Providers, Skills
    pub(in crate::ui) browser_ui: BrowserSettingsUi,
    pub(in crate::ui) vault_key_input: Entity<InputState>,
    pub(in crate::ui) provider_ui: ProviderWorkbenchUi,
    pub(in crate::ui) skill_ui: SkillEditorUi,

    // Settings → Workspace, Browser, Appearance, Shortcuts, Plugins (MCP) & Code Review inputs (`9a`–`9j`)
    pub(in crate::ui) ws_general_dir_input: Entity<InputState>,
    pub(in crate::ui) ws_wt_prefix_input: Entity<InputState>,
    pub(in crate::ui) ws_chromium_path_input: Entity<InputState>,
    pub(in crate::ui) ws_browser_proxy_input: Entity<InputState>,
    pub(in crate::ui) ws_allowed_origin_input: Entity<InputState>,
    pub(in crate::ui) ws_push_bridge_input: Entity<InputState>,
    pub(in crate::ui) ws_inputs_synced_host: String,
    pub(in crate::ui) folder_filter_input: Entity<InputState>,
    pub(in crate::ui) dropdown_filter_input: Entity<InputState>,
    pub(in crate::ui) settings_search_input: Entity<InputState>,
    pub(in crate::ui) contrast_slider: Entity<SliderState>,
    pub(in crate::ui) bg_color_picker: Entity<ColorPickerState>,
    pub(in crate::ui) fg_color_picker: Entity<ColorPickerState>,
    pub(in crate::ui) shortcut_search_input: Entity<InputState>,
    pub(in crate::ui) mcp_name_input: Entity<InputState>,
    pub(in crate::ui) mcp_command_input: Entity<InputState>,
    pub(in crate::ui) mcp_args_input: Entity<InputState>,
    pub(in crate::ui) mcp_url_input: Entity<InputState>,
    pub(in crate::ui) mcp_form_agent: AgentKind,
    pub(in crate::ui) mcp_form_transport: McpTransportKind,
    pub(in crate::ui) review_guidelines_input: Entity<TextareaState>,
    pub(in crate::ui) review_project_rule_input: Entity<TextareaState>,
    pub(in crate::ui) review_rule_project_id: Option<String>,
}
