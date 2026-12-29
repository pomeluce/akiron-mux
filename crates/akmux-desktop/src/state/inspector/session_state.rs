//! Per-session Right Sidebar (Inspector) state snapshots and lifecycle cleanup.
//!
//! Each conversation (`ThreadId`) owns its own open/closed state, right-sidebar tabs,
//! Files/Diff/Browser/SideChat state, and references to live Host PTY terminals so
//! switching conversations behaves like ChatGPT (new/other threads start closed & empty,
//! while returning to a previously visited thread restores its exact right-sidebar state).

use std::collections::{HashMap, HashSet};

use akmux_protocol::*;

use crate::state::{BrowserConsoleFilter, BrowserDrawerKind, InspectorTab, RightSidebarTab, RightTabKind, WorkspaceState};

#[derive(Clone, Debug)]
pub struct ThreadSidebarSnapshot
{
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub right_tabs: Vec<RightSidebarTab>,
    pub active_right_tab_id: Option<String>,

    // Side Chat
    pub side_chat_thread: Option<Thread>,
    pub side_chat_agent: Option<AgentKind>,
    pub side_chat_model: Option<String>,
    pub side_chat_thinking: Option<String>,
    pub side_chat_permission: Option<ApprovalPermissionMode>,

    // Files
    pub workspace_current_rel: String,
    pub workspace_include_hidden: bool,
    pub workspace_dir_entries: Vec<WorkspaceDirEntry>,
    pub workspace_expanded_dirs: HashSet<String>,
    pub workspace_dir_cache: HashMap<String, Vec<WorkspaceDirEntry>>,
    pub workspace_search_query: String,
    pub workspace_search_hits: Vec<WorkspaceDirEntry>,
    pub workspace_file_preview: Option<WorkspaceFilePreview>,
    pub files_markdown_source_mode: bool,

    // Diff
    pub diff_scope: GitDiffScope,
    pub diff_commits: Vec<GitCommitInfo>,
    pub diff_target_turn_id: Option<String>,
    pub diff_patch: String,
    pub diff_files: Vec<GitDiffFileSummary>,
    pub diff_additions: u32,
    pub diff_deletions: u32,
    pub diff_split_mode: bool,
    pub diff_selected_file: Option<String>,

    // Browser
    pub browser_session: Option<BrowserSessionInfo>,
    pub browser_console_entries: Vec<BrowserConsoleEntry>,
    pub browser_network_errors: Vec<String>,
    pub browser_latest_frame_base64: Option<String>,
    pub browser_proxy_url: Option<String>,
    pub browser_pick_mode: bool,
    pub browser_hovered_element: Option<BrowserElementPick>,
    pub browser_console_open: bool,
    pub browser_console_filter: BrowserConsoleFilter,
    pub browser_find_open: bool,
    pub browser_find_query: String,
    pub browser_find_active: u32,
    pub browser_find_total: u32,
    pub browser_zoom_pct: u32,
    pub browser_device_toolbar_open: bool,
    pub browser_drawer: BrowserDrawerKind,
}

impl Default for ThreadSidebarSnapshot
{
    fn default() -> Self
    {
        Self {
            inspector_open: false,
            inspector_tab: InspectorTab::Home,
            right_tabs: Vec::new(),
            active_right_tab_id: None,
            side_chat_thread: None,
            side_chat_agent: None,
            side_chat_model: None,
            side_chat_thinking: None,
            side_chat_permission: None,
            workspace_current_rel: String::new(),
            workspace_include_hidden: false,
            workspace_dir_entries: Vec::new(),
            workspace_expanded_dirs: HashSet::new(),
            workspace_dir_cache: HashMap::new(),
            workspace_search_query: String::new(),
            workspace_search_hits: Vec::new(),
            workspace_file_preview: None,
            files_markdown_source_mode: false,
            diff_scope: GitDiffScope::Uncommitted,
            diff_commits: Vec::new(),
            diff_target_turn_id: None,
            diff_patch: String::new(),
            diff_files: Vec::new(),
            diff_additions: 0,
            diff_deletions: 0,
            diff_split_mode: false,
            diff_selected_file: None,
            browser_session: None,
            browser_console_entries: Vec::new(),
            browser_network_errors: Vec::new(),
            browser_latest_frame_base64: None,
            browser_proxy_url: None,
            browser_pick_mode: false,
            browser_hovered_element: None,
            browser_console_open: false,
            browser_console_filter: BrowserConsoleFilter::All,
            browser_find_open: false,
            browser_find_query: String::new(),
            browser_find_active: 0,
            browser_find_total: 0,
            browser_zoom_pct: 100,
            browser_device_toolbar_open: false,
            browser_drawer: BrowserDrawerKind::None,
        }
    }
}

impl WorkspaceState
{
    fn take_active_sidebar_snapshot(&mut self) -> ThreadSidebarSnapshot
    {
        ThreadSidebarSnapshot {
            inspector_open: std::mem::replace(&mut self.inspector_open, false),
            inspector_tab: std::mem::replace(&mut self.inspector_tab, InspectorTab::Home),
            right_tabs: std::mem::take(&mut self.right_tabs),
            active_right_tab_id: self.active_right_tab_id.take(),
            side_chat_thread: self.side_chat_thread.take(),
            side_chat_agent: self.side_chat_agent.take(),
            side_chat_model: self.side_chat_model.take(),
            side_chat_thinking: self.side_chat_thinking.take(),
            side_chat_permission: self.side_chat_permission.take(),
            workspace_current_rel: std::mem::take(&mut self.workspace_current_rel),
            workspace_include_hidden: std::mem::replace(&mut self.workspace_include_hidden, false),
            workspace_dir_entries: std::mem::take(&mut self.workspace_dir_entries),
            workspace_expanded_dirs: std::mem::take(&mut self.workspace_expanded_dirs),
            workspace_dir_cache: std::mem::take(&mut self.workspace_dir_cache),
            workspace_search_query: std::mem::take(&mut self.workspace_search_query),
            workspace_search_hits: std::mem::take(&mut self.workspace_search_hits),
            workspace_file_preview: self.workspace_file_preview.take(),
            files_markdown_source_mode: std::mem::replace(&mut self.files_markdown_source_mode, false),
            diff_scope: std::mem::replace(&mut self.diff_scope, GitDiffScope::Uncommitted),
            diff_commits: std::mem::take(&mut self.diff_commits),
            diff_target_turn_id: self.diff_target_turn_id.take(),
            diff_patch: std::mem::take(&mut self.diff_patch),
            diff_files: std::mem::take(&mut self.diff_files),
            diff_additions: std::mem::replace(&mut self.diff_additions, 0),
            diff_deletions: std::mem::replace(&mut self.diff_deletions, 0),
            diff_split_mode: std::mem::replace(&mut self.diff_split_mode, false),
            diff_selected_file: self.diff_selected_file.take(),
            browser_session: self.browser_session.take(),
            browser_console_entries: std::mem::take(&mut self.browser_console_entries),
            browser_network_errors: std::mem::take(&mut self.browser_network_errors),
            browser_latest_frame_base64: self.browser_latest_frame_base64.take(),
            browser_proxy_url: self.browser_proxy_url.take(),
            browser_pick_mode: std::mem::replace(&mut self.browser_pick_mode, false),
            browser_hovered_element: self.browser_hovered_element.take(),
            browser_console_open: std::mem::replace(&mut self.browser_console_open, false),
            browser_console_filter: std::mem::replace(&mut self.browser_console_filter, BrowserConsoleFilter::All),
            browser_find_open: std::mem::replace(&mut self.browser_find_open, false),
            browser_find_query: std::mem::take(&mut self.browser_find_query),
            browser_find_active: std::mem::replace(&mut self.browser_find_active, 0),
            browser_find_total: std::mem::replace(&mut self.browser_find_total, 0),
            browser_zoom_pct: std::mem::replace(&mut self.browser_zoom_pct, 100),
            browser_device_toolbar_open: std::mem::replace(&mut self.browser_device_toolbar_open, false),
            browser_drawer: std::mem::replace(&mut self.browser_drawer, BrowserDrawerKind::None),
        }
    }

    fn apply_sidebar_snapshot(&mut self, snap: ThreadSidebarSnapshot)
    {
        self.inspector_open = snap.inspector_open;
        self.inspector_tab = snap.inspector_tab;
        self.right_tabs = snap.right_tabs;
        self.active_right_tab_id = snap.active_right_tab_id;
        self.side_chat_thread = snap.side_chat_thread;
        self.side_chat_agent = snap.side_chat_agent;
        self.side_chat_model = snap.side_chat_model;
        self.side_chat_thinking = snap.side_chat_thinking;
        self.side_chat_permission = snap.side_chat_permission;
        self.workspace_current_rel = snap.workspace_current_rel;
        self.workspace_include_hidden = snap.workspace_include_hidden;
        self.workspace_dir_entries = snap.workspace_dir_entries;
        self.workspace_expanded_dirs = snap.workspace_expanded_dirs;
        self.workspace_dir_cache = snap.workspace_dir_cache;
        self.workspace_search_query = snap.workspace_search_query;
        self.workspace_search_hits = snap.workspace_search_hits;
        self.workspace_file_preview = snap.workspace_file_preview;
        self.files_markdown_source_mode = snap.files_markdown_source_mode;
        self.diff_scope = snap.diff_scope;
        self.diff_commits = snap.diff_commits;
        self.diff_target_turn_id = snap.diff_target_turn_id;
        self.diff_patch = snap.diff_patch;
        self.diff_files = snap.diff_files;
        self.diff_additions = snap.diff_additions;
        self.diff_deletions = snap.diff_deletions;
        self.diff_split_mode = snap.diff_split_mode;
        self.diff_selected_file = snap.diff_selected_file;
        self.browser_session = snap.browser_session;
        self.browser_console_entries = snap.browser_console_entries;
        self.browser_network_errors = snap.browser_network_errors;
        self.browser_latest_frame_base64 = snap.browser_latest_frame_base64;
        self.browser_proxy_url = snap.browser_proxy_url;
        self.browser_pick_mode = snap.browser_pick_mode;
        self.browser_hovered_element = snap.browser_hovered_element;
        self.browser_console_open = snap.browser_console_open;
        self.browser_console_filter = snap.browser_console_filter;
        self.browser_find_open = snap.browser_find_open;
        self.browser_find_query = snap.browser_find_query;
        self.browser_find_active = snap.browser_find_active;
        self.browser_find_total = snap.browser_find_total;
        self.browser_zoom_pct = snap.browser_zoom_pct;
        self.browser_device_toolbar_open = snap.browser_device_toolbar_open;
        self.browser_drawer = snap.browser_drawer;
        self.browser_last_picked_element = None;
        self.side_chat_pending_scroll_to_bottom = false;
        self.sync_inspector_tab_from_active_right_tab();
    }

    fn release_sidebar_snapshot_resources(&mut self, snap: ThreadSidebarSnapshot)
    {
        for tab in &snap.right_tabs {
            if let RightTabKind::Terminal { pty_id } = &tab.kind {
                self.close_host_terminal(pty_id);
            }
        }
        if let Some(sess) = snap.browser_session {
            if let Some(client) = self.active_client() {
                let _ = client.call(RpcRequest::CloseBrowserSession { session_id: sess.session_id });
            }
        }
    }

    /// Saves the currently active Right Sidebar state under `thread_id` (or removes any stale
    /// entry if the sidebar is closed and has no tabs) and resets the active slots to empty/closed.
    pub(in crate::state) fn park_active_sidebar_for_thread(&mut self, thread_id: &str)
    {
        let snap = self.take_active_sidebar_snapshot();
        self.browser_last_picked_element = None;
        self.side_chat_pending_scroll_to_bottom = false;
        if snap.inspector_open || !snap.right_tabs.is_empty() {
            self.thread_sidebar_states.insert(thread_id.to_owned(), snap);
        } else {
            self.thread_sidebar_states.remove(thread_id);
            self.release_sidebar_snapshot_resources(snap);
        }
    }

    /// Restores a previously parked Right Sidebar state for `thread_id`, or resets the sidebar
    /// to closed & empty when visiting a thread that has no saved sidebar state.
    pub(in crate::state) fn restore_sidebar_for_thread(&mut self, thread_id: &str)
    {
        let snap = self.thread_sidebar_states.remove(thread_id).unwrap_or_default();
        self.apply_sidebar_snapshot(snap);
    }

    /// Closes any PTYs and daemon browser sessions attached to the currently active Right Sidebar
    /// and resets all active Right Sidebar fields to closed & empty.
    pub(in crate::state) fn close_active_sidebar_and_reset(&mut self)
    {
        let snap = self.take_active_sidebar_snapshot();
        self.browser_last_picked_element = None;
        self.side_chat_pending_scroll_to_bottom = false;
        self.release_sidebar_snapshot_resources(snap);
    }

    /// Cleans up a parked Right Sidebar state belonging to a deleted or archived thread.
    pub(in crate::state) fn cleanup_parked_sidebar_for_thread(&mut self, thread_id: &str)
    {
        if let Some(snap) = self.thread_sidebar_states.remove(thread_id) {
            self.release_sidebar_snapshot_resources(snap);
        }
    }

    /// Releases all active and parked Right Sidebar sessions (used when switching Hosts).
    pub(in crate::state) fn cleanup_all_sidebar_states(&mut self)
    {
        let parked: Vec<ThreadSidebarSnapshot> = self.thread_sidebar_states.drain().map(|(_, v)| v).collect();
        for snap in parked {
            self.release_sidebar_snapshot_resources(snap);
        }
        self.close_active_sidebar_and_reset();
    }

    /// Returns `true` when `pty_id` is referenced by either the active thread or any parked thread's sidebar.
    pub fn has_terminal_tab_anywhere(&self, pty_id: &str) -> bool
    {
        let in_active = self.right_tabs.iter().any(|t| matches!(&t.kind, RightTabKind::Terminal { pty_id: pid } if pid == pty_id));
        if in_active {
            return true;
        }
        self.thread_sidebar_states
            .values()
            .any(|snap| snap.right_tabs.iter().any(|t| matches!(&t.kind, RightTabKind::Terminal { pty_id: pid } if pid == pty_id)))
    }

    /// Updates a terminal tab's title in either the active sidebar or whichever parked thread owns `pty_id`.
    pub(in crate::state) fn set_terminal_tab_title_anywhere(&mut self, pty_id: &str, tab_title: String)
    {
        if let Some(tab) = self
            .right_tabs
            .iter_mut()
            .find(|t| matches!(&t.kind, RightTabKind::Terminal { pty_id: pid } if pid == pty_id))
        {
            tab.title = tab_title;
            return;
        }
        for snap in self.thread_sidebar_states.values_mut() {
            if let Some(tab) = snap
                .right_tabs
                .iter_mut()
                .find(|t| matches!(&t.kind, RightTabKind::Terminal { pty_id: pid } if pid == pty_id))
            {
                tab.title = tab_title;
                return;
            }
        }
    }

    /// Removes an exited PTY's tab from whichever parked thread owned it.
    pub(in crate::state) fn remove_exited_parked_terminal_tab(&mut self, pty_id: &str)
    {
        for snap in self.thread_sidebar_states.values_mut() {
            let Some(idx) = snap
                .right_tabs
                .iter()
                .position(|t| matches!(&t.kind, RightTabKind::Terminal { pty_id: pid } if pid == pty_id))
            else {
                continue;
            };
            let removed = snap.right_tabs.remove(idx);
            if snap.right_tabs.is_empty() {
                snap.active_right_tab_id = None;
                snap.inspector_open = false;
                snap.inspector_tab = InspectorTab::Home;
            } else if snap.active_right_tab_id.as_deref() == Some(removed.id.as_str()) {
                let next_idx = idx.min(snap.right_tabs.len() - 1);
                snap.active_right_tab_id = Some(snap.right_tabs[next_idx].id.clone());
                snap.inspector_tab = match &snap.right_tabs[next_idx].kind {
                    RightTabKind::Home => InspectorTab::Home,
                    RightTabKind::Browser { .. } => InspectorTab::Browser,
                    RightTabKind::Files => InspectorTab::Files,
                    RightTabKind::SideChat { .. } => InspectorTab::SideChat,
                    RightTabKind::Changes => InspectorTab::Diff,
                    RightTabKind::Terminal { .. } => InspectorTab::Terminal,
                };
            }
            return;
        }
    }

    /// Forwards live thread events to any parked thread whose Side Chat matches `thread_id`.
    pub(in crate::state) fn for_each_parked_side_chat(&mut self, mut f: impl FnMut(&mut Option<Thread>))
    {
        for snap in self.thread_sidebar_states.values_mut() {
            if snap.side_chat_thread.is_some() {
                f(&mut snap.side_chat_thread);
            }
        }
    }
}
