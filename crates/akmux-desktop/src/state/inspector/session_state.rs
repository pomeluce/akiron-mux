//! Per-session Right Sidebar (Inspector) state snapshots and lifecycle cleanup.
//!
//! Each conversation (`ThreadId`) owns its own open/closed state, right-sidebar tabs,
//! Files/Diff/Browser/SideChat state, and references to live Host PTY terminals so
//! switching conversations behaves like ChatGPT (new/other threads start closed & empty,
//! while returning to a previously visited thread restores its exact right-sidebar state).

use std::collections::{HashMap, HashSet};

use akmux_protocol::*;

use crate::state::{BrowserConsoleFilter, BrowserDrawerKind, InspectorTab, RightSidebarTab, RightTabKind, WorkspaceState};

macro_rules! define_thread_sidebar_snapshot {
    (
        $( $field:ident : $ty:ty = $default:expr ),* $(,)?
    ) => {
        #[derive(Clone, Debug)]
        pub struct ThreadSidebarSnapshot
        {
            $( pub $field: $ty, )*
        }

        impl Default for ThreadSidebarSnapshot
        {
            fn default() -> Self
            {
                Self {
                    $( $field: $default, )*
                }
            }
        }

        impl WorkspaceState
        {
            fn take_active_sidebar_snapshot(&mut self) -> ThreadSidebarSnapshot
            {
                let blank = ThreadSidebarSnapshot::default();
                ThreadSidebarSnapshot {
                    $( $field: std::mem::replace(&mut self.$field, blank.$field), )*
                }
            }

            fn apply_sidebar_snapshot(&mut self, snap: ThreadSidebarSnapshot)
            {
                $( self.$field = snap.$field; )*
                self.browser_last_picked_element = None;
                self.side_chat_pending_scroll_to_bottom = false;
                self.sync_inspector_tab_from_active_right_tab();
            }
        }
    };
}

define_thread_sidebar_snapshot! {
    inspector_open: bool = false,
    inspector_tab: InspectorTab = InspectorTab::Home,
    right_tabs: Vec<RightSidebarTab> = Vec::new(),
    active_right_tab_id: Option<String> = None,

    // Side Chat
    side_chat_thread: Option<Thread> = None,
    side_chat_timeline_grew: bool = false,
    side_chat_agent: Option<AgentKind> = None,
    side_chat_model: Option<String> = None,
    side_chat_thinking: Option<String> = None,
    side_chat_permission: Option<ApprovalPermissionMode> = None,

    // Files
    workspace_current_rel: String = String::new(),
    workspace_include_hidden: bool = false,
    workspace_dir_entries: Vec<WorkspaceDirEntry> = Vec::new(),
    workspace_expanded_dirs: HashSet<String> = HashSet::new(),
    workspace_dir_cache: HashMap<String, Vec<WorkspaceDirEntry>> = HashMap::new(),
    workspace_search_query: String = String::new(),
    workspace_search_hits: Vec<WorkspaceDirEntry> = Vec::new(),
    workspace_file_preview: Option<WorkspaceFilePreview> = None,
    workspace_files_dirty: bool = false,
    files_markdown_source_mode: bool = false,

    // Diff
    diff_scope: GitDiffScope = GitDiffScope::Uncommitted,
    diff_commits: Vec<GitCommitInfo> = Vec::new(),
    diff_target_turn_id: Option<String> = None,
    diff_patch: String = String::new(),
    diff_files: Vec<GitDiffFileSummary> = Vec::new(),
    diff_additions: u32 = 0,
    diff_deletions: u32 = 0,
    diff_split_mode: bool = false,
    diff_selected_file: Option<String> = None,

    // Browser
    browser_session: Option<BrowserSessionInfo> = None,
    browser_console_entries: Vec<BrowserConsoleEntry> = Vec::new(),
    browser_network_errors: Vec<String> = Vec::new(),
    browser_latest_frame_base64: Option<String> = None,
    browser_proxy_url: Option<String> = None,
    browser_pick_mode: bool = false,
    browser_hovered_element: Option<BrowserElementPick> = None,
    browser_console_open: bool = false,
    browser_console_filter: BrowserConsoleFilter = BrowserConsoleFilter::All,
    browser_find_open: bool = false,
    browser_find_query: String = String::new(),
    browser_find_active: u32 = 0,
    browser_find_total: u32 = 0,
    browser_zoom_pct: u32 = 100,
    browser_device_toolbar_open: bool = false,
    browser_drawer: BrowserDrawerKind = BrowserDrawerKind::None,
}

impl WorkspaceState
{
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

#[cfg(test)]
mod tests
{
    use std::sync::Arc;

    use akmux_protocol::HostKind;

    use crate::client::InMemoryHostAdapter;
    use crate::state::{InspectorTab, RightSidebarTab, RightTabKind, WorkspaceState};

    #[test]
    fn thread_sidebar_snapshot_isolates_workspace_files_dirty_and_side_chat_grew()
    {
        let mut st = WorkspaceState::new(Arc::new(InMemoryHostAdapter::seeded("local", "Local", HostKind::Local)));
        st.inspector_open = true;
        st.inspector_tab = InspectorTab::Files;
        st.right_tabs = vec![RightSidebarTab {
            id: "tab-1".into(),
            kind: RightTabKind::Files,
            title: "Files".into(),
        }];
        st.active_right_tab_id = Some("tab-1".into());
        st.workspace_files_dirty = true;
        st.side_chat_timeline_grew = true;

        st.park_active_sidebar_for_thread("thr-a");
        assert!(!st.inspector_open);
        assert!(!st.workspace_files_dirty);
        assert!(!st.side_chat_timeline_grew);

        st.restore_sidebar_for_thread("thr-b");
        assert!(!st.workspace_files_dirty);
        assert!(!st.side_chat_timeline_grew);

        st.restore_sidebar_for_thread("thr-a");
        assert!(st.inspector_open);
        assert!(st.workspace_files_dirty);
        assert!(st.side_chat_timeline_grew);
    }
}
