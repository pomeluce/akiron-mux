//! Inspector & ChatGPT-style Right Sidebar controllers:
//! - `mod.rs`: Dynamic Multi-Tab Right Sidebar (`Home`, `Browser`, `Files`, `SideChat`, `Changes`, `Terminal`)
//! - `side_chat_terminal.rs`: Host-native PTY terminals, cross-host folder/file picker, per-turn undo, and Side Chat
//! - `files.rs`: Workspace File Explorer (expandable tree, preview, search, composer citations)
//! - `diff.rs`: Git Diff scopes, staging/commit/discard, inline review comments, and worktree handoff/merge
//! - `browser_session.rs`: Browser session lifecycle, tabs, navigation, input, viewport, and diagnostics
//! - `browser_tools.rs`: Browser find, zoom, PDF/screenshot, history/downloads, clear data, pick element, proxy, runtime
//! - `browser_data.rs`: Browser extensions, password manager, and autofill contacts
//! - `automations.rs`: Scheduled Tasks & Automation Inbox controllers

mod automations;
mod browser_data;
mod browser_session;
mod browser_tools;
mod diff;
mod files;
mod session_state;
mod side_chat_terminal;

pub use session_state::ThreadSidebarSnapshot;

use akmux_protocol::*;

use super::{InspectorTab, RightSidebarTab, RightTabKind, ShellMode, ToastLevel, WorkspaceState};
use crate::i18n::{self, Language};

impl WorkspaceState
{
    // ---- ChatGPT-Style Right Sidebar Multi-Tab Controllers (`2a`–`2g`) ----

    /// Returns `true` when on a blank/empty session without an active thread or selected project (`2g`).
    pub fn is_empty_session_context(&self) -> bool
    {
        self.active_thread.is_none() && self.new_thread_draft.project_id.is_none()
    }

    /// Returns `true` when the active thread or new-thread draft belongs to Session Space (`#10`).
    /// Session Space threads do not expose Side Chat, Terminal, or Git Changes in the Right Sidebar.
    pub fn is_session_space_context(&self) -> bool
    {
        if let Some(active) = &self.active_thread {
            return active.summary.space == ThreadSpace::Session;
        }
        self.new_thread_draft.space == ThreadSpace::Session
    }

    /// Removes Side Chat, Terminal, and Changes tabs when entering Session Space (`#10`).
    pub fn prune_session_disallowed_right_tabs(&mut self)
    {
        if !self.is_session_space_context() {
            return;
        }
        let pruned_ptys: Vec<String> = self
            .right_tabs
            .iter()
            .filter_map(|t| match &t.kind {
                RightTabKind::Terminal { pty_id } => Some(pty_id.clone()),
                _ => None,
            })
            .collect();
        for pid in pruned_ptys {
            self.close_host_terminal(&pid);
        }
        self.right_tabs
            .retain(|t| !matches!(t.kind, RightTabKind::SideChat { .. } | RightTabKind::Terminal { .. } | RightTabKind::Changes));
        if let Some(aid) = &self.active_right_tab_id {
            if !self.right_tabs.iter().any(|t| &t.id == aid) {
                self.active_right_tab_id = self.right_tabs.first().map(|t| t.id.clone());
            }
        }
        if self.inspector_open && self.right_tabs.is_empty() {
            let _ = self.new_right_tab_home();
        } else {
            self.sync_inspector_tab_from_active_right_tab();
        }
    }

    pub fn right_tab_default_title(&self, kind: &RightTabKind) -> String
    {
        let lang = self.language;
        match kind {
            RightTabKind::Home => i18n::text(lang, "right.new_tab").to_owned(),
            RightTabKind::Browser { page_title, url, .. } => {
                if !page_title.trim().is_empty() {
                    page_title.clone()
                } else if !url.trim().is_empty() && url != "about:blank" {
                    url.clone()
                } else {
                    i18n::text(lang, "inspector.browser").to_owned()
                }
            }
            RightTabKind::Files => i18n::text(lang, "inspector.files").to_owned(),
            RightTabKind::SideChat { .. } => i18n::text(lang, "right.side_chat").to_owned(),
            RightTabKind::Changes => i18n::text(lang, "right.changes").to_owned(),
            RightTabKind::Terminal { .. } => i18n::text(lang, "right.terminal").to_owned(),
        }
    }

    pub(super) fn sync_inspector_tab_from_active_right_tab(&mut self)
    {
        if let Some(tab) = self.active_right_tab() {
            self.inspector_tab = match &tab.kind {
                RightTabKind::Home => InspectorTab::Home,
                RightTabKind::Browser { .. } => InspectorTab::Browser,
                RightTabKind::Files => InspectorTab::Files,
                RightTabKind::SideChat { .. } => InspectorTab::SideChat,
                RightTabKind::Changes => InspectorTab::Diff,
                RightTabKind::Terminal { .. } => InspectorTab::Terminal,
            };
        }
    }

    pub fn ensure_right_sidebar_open_home(&mut self)
    {
        self.shell_mode = ShellMode::Workspace;
        self.inspector_open = true;
        if self.right_tabs.is_empty() {
            let _ = self.new_right_tab_home();
        } else if self.active_right_tab_id.is_none() {
            self.active_right_tab_id = self.right_tabs.first().map(|t| t.id.clone());
            self.sync_inspector_tab_from_active_right_tab();
        }
    }

    pub fn new_right_tab_home(&mut self) -> String
    {
        let id = format!("rtab-{}", self.next_right_tab_seq);
        self.next_right_tab_seq += 1;
        let title = self.right_tab_default_title(&RightTabKind::Home);
        self.right_tabs.push(RightSidebarTab {
            id: id.clone(),
            kind: RightTabKind::Home,
            title,
        });
        self.active_right_tab_id = Some(id.clone());
        self.inspector_open = true;
        self.sync_inspector_tab_from_active_right_tab();
        id
    }

    pub fn active_right_tab(&self) -> Option<&RightSidebarTab>
    {
        let aid = self.active_right_tab_id.as_deref()?;
        self.right_tabs.iter().find(|t| t.id == aid)
    }

    pub fn active_right_tab_mut(&mut self) -> Option<&mut RightSidebarTab>
    {
        let aid = self.active_right_tab_id.clone()?;
        self.right_tabs.iter_mut().find(|t| t.id == aid)
    }

    pub fn select_right_tab(&mut self, tab_id: &str)
    {
        if self.right_tabs.iter().any(|t| t.id == tab_id) {
            self.active_right_tab_id = Some(tab_id.to_owned());
            self.sync_inspector_tab_from_active_right_tab();
            match self.inspector_tab {
                InspectorTab::Files => {
                    let _ = self.refresh_workspace_dir(None);
                }
                InspectorTab::Diff => {
                    let _ = self.refresh_active_diff();
                }
                InspectorTab::Browser => {
                    self.activate_active_browser_right_tab();
                }
                _ => {}
            }
        }
    }

    /// Closes a right-sidebar tab, cleaning up its Host PTY or daemon Browser tab cleanly (`#1`, `#4`, `#10`).
    pub fn close_right_tab(&mut self, tab_id: &str) -> Option<String>
    {
        let idx = self.right_tabs.iter().position(|t| t.id == tab_id)?;
        let removed = self.right_tabs.remove(idx);
        let mut closed_browser_tabs = Vec::new();
        let closed_pty = match removed.kind {
            RightTabKind::Terminal { pty_id } => {
                self.close_host_terminal(&pty_id);
                Some(pty_id)
            }
            RightTabKind::Browser { browser_tab_id, .. } => {
                if let Some(btid) = browser_tab_id {
                    closed_browser_tabs.push(btid);
                }
                None
            }
            _ => None,
        };
        if self.right_tabs.is_empty() {
            self.active_right_tab_id = None;
            self.inspector_open = false;
        } else if self.active_right_tab_id.as_deref() == Some(tab_id) {
            let next_idx = idx.min(self.right_tabs.len() - 1);
            self.active_right_tab_id = Some(self.right_tabs[next_idx].id.clone());
            self.sync_inspector_tab_from_active_right_tab();
        }
        self.cleanup_closed_daemon_browser_tabs(closed_browser_tabs);
        closed_pty
    }

    /// Closes all right-sidebar tabs except `keep_tab_id`, terminating any closed PTYs & daemon browser tabs (`#1`, `#6`).
    pub fn close_other_right_tabs(&mut self, keep_tab_id: &str)
    {
        if !self.right_tabs.iter().any(|t| t.id == keep_tab_id) {
            return;
        }
        let mut closing_ptys = Vec::new();
        let mut closing_brw = Vec::new();
        for t in self.right_tabs.iter().filter(|t| t.id != keep_tab_id) {
            match &t.kind {
                RightTabKind::Terminal { pty_id } => closing_ptys.push(pty_id.clone()),
                RightTabKind::Browser { browser_tab_id: Some(btid), .. } => closing_brw.push(btid.clone()),
                _ => {}
            }
        }
        for pid in closing_ptys {
            self.close_host_terminal(&pid);
        }
        self.right_tabs.retain(|t| t.id == keep_tab_id);
        self.active_right_tab_id = Some(keep_tab_id.to_owned());
        self.sync_inspector_tab_from_active_right_tab();
        self.cleanup_closed_daemon_browser_tabs(closing_brw);
    }

    /// Closes all right-sidebar tabs positioned to the right of `tab_id` (`#1`, `#6`).
    pub fn close_right_tabs_to_right(&mut self, tab_id: &str)
    {
        let Some(idx) = self.right_tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        if idx + 1 >= self.right_tabs.len() {
            return;
        }
        let mut closing_brw = Vec::new();
        let removed: Vec<RightSidebarTab> = self.right_tabs.drain((idx + 1)..).collect();
        for tab in removed {
            match tab.kind {
                RightTabKind::Terminal { pty_id } => self.close_host_terminal(&pty_id),
                RightTabKind::Browser { browser_tab_id: Some(btid), .. } => closing_brw.push(btid),
                _ => {}
            }
        }
        if let Some(aid) = &self.active_right_tab_id {
            if !self.right_tabs.iter().any(|t| &t.id == aid) {
                self.active_right_tab_id = Some(tab_id.to_owned());
            }
        }
        self.sync_inspector_tab_from_active_right_tab();
        self.cleanup_closed_daemon_browser_tabs(closing_brw);
    }

    /// Closes every right-sidebar tab, cleans up Terminal PTYs & daemon browser session, and collapses sidebar (`#1`, `#6`).
    pub fn close_all_right_tabs(&mut self)
    {
        let mut closing_ptys = Vec::new();
        let mut closing_brw = Vec::new();
        for t in &self.right_tabs {
            match &t.kind {
                RightTabKind::Terminal { pty_id } => closing_ptys.push(pty_id.clone()),
                RightTabKind::Browser { browser_tab_id: Some(btid), .. } => closing_brw.push(btid.clone()),
                _ => {}
            }
        }
        for pid in closing_ptys {
            self.close_host_terminal(&pid);
        }
        self.right_tabs.clear();
        self.active_right_tab_id = None;
        self.inspector_open = false;
        self.cleanup_closed_daemon_browser_tabs(closing_brw);
    }

    /// Transforms the currently active right-sidebar tab (typically `Home`) into the chosen tool (`2a`–`2f`, `#10`).
    pub fn transform_active_right_tab(&mut self, kind: RightTabKind) -> String
    {
        if self.is_session_space_context() && matches!(kind, RightTabKind::SideChat { .. } | RightTabKind::Terminal { .. } | RightTabKind::Changes) {
            return self.active_right_tab_id.clone().unwrap_or_default();
        }
        self.shell_mode = ShellMode::Workspace;
        self.inspector_open = true;
        if self.active_right_tab_id.is_none() || self.right_tabs.is_empty() {
            let _ = self.new_right_tab_home();
        }
        let title = self.right_tab_default_title(&kind);
        let tid = if let Some(tab) = self.active_right_tab_mut() {
            tab.kind = kind.clone();
            tab.title = title;
            tab.id.clone()
        } else {
            let id = format!("rtab-{}", self.next_right_tab_seq);
            self.next_right_tab_seq += 1;
            self.right_tabs.push(RightSidebarTab {
                id: id.clone(),
                kind: kind.clone(),
                title,
            });
            self.active_right_tab_id = Some(id.clone());
            id
        };
        self.sync_inspector_tab_from_active_right_tab();
        match &kind {
            RightTabKind::Files => {
                let _ = self.refresh_workspace_dir(None);
            }
            RightTabKind::Changes => {
                let _ = self.refresh_active_diff();
            }
            RightTabKind::Browser { .. } => {
                self.activate_active_browser_right_tab();
            }
            RightTabKind::SideChat { .. } => {
                self.seed_side_chat_defaults_from_composer();
            }
            _ => {}
        }
        tid
    }

    /// Opens or focuses a right-sidebar tool tab (reusing an existing Files/Changes/SideChat/Browser tab if open,
    /// converting an active Home tab, or spawning a new tab).
    pub fn open_right_tool(&mut self, tab: InspectorTab) -> Option<String>
    {
        if self.is_session_space_context() && matches!(tab, InspectorTab::SideChat | InspectorTab::Terminal | InspectorTab::Diff) {
            self.push_toast(
                ToastLevel::Info,
                match self.language {
                    Language::ZhCn => "会话分区仅支持内置浏览器与会话文件查看；终端、侧边聊天与代码变更请在项目分区中使用。",
                    Language::English => "Session Space supports Browser & Session Files only; Side Chat, Terminal, and Changes are available in Project Space.",
                },
            );
            return None;
        }
        self.shell_mode = ShellMode::Workspace;
        self.inspector_open = true;
        if tab == InspectorTab::Home {
            return Some(self.new_right_tab_home());
        }
        let existing_id = self
            .right_tabs
            .iter()
            .find(|t| {
                matches!(
                    (&t.kind, tab),
                    (RightTabKind::Files, InspectorTab::Files)
                        | (RightTabKind::Changes, InspectorTab::Diff)
                        | (RightTabKind::Browser { .. }, InspectorTab::Browser)
                        | (RightTabKind::SideChat { .. }, InspectorTab::SideChat)
                        | (RightTabKind::Terminal { .. }, InspectorTab::Terminal)
                )
            })
            .map(|t| t.id.clone());

        if let Some(eid) = existing_id {
            self.select_right_tab(&eid);
            return Some(eid);
        }

        let new_kind = match tab {
            InspectorTab::Files => RightTabKind::Files,
            InspectorTab::Diff => RightTabKind::Changes,
            InspectorTab::Browser => RightTabKind::Browser {
                url: String::new(),
                page_title: String::new(),
                browser_tab_id: None,
            },
            InspectorTab::SideChat => RightTabKind::SideChat {
                thread_id: self.side_chat_thread.as_ref().map(|t| t.summary.id.clone()),
            },
            InspectorTab::Terminal => {
                let pty_id = format!("pty-{}", self.next_right_tab_seq);
                self.next_right_tab_seq += 1;
                RightTabKind::Terminal { pty_id }
            }
            InspectorTab::Home => RightTabKind::Home,
        };

        let active_is_home = self.active_right_tab().is_some_and(|t| matches!(t.kind, RightTabKind::Home));
        if active_is_home || self.right_tabs.is_empty() {
            Some(self.transform_active_right_tab(new_kind))
        } else {
            let id = format!("rtab-{}", self.next_right_tab_seq);
            self.next_right_tab_seq += 1;
            let title = self.right_tab_default_title(&new_kind);
            self.right_tabs.push(RightSidebarTab {
                id: id.clone(),
                kind: new_kind.clone(),
                title,
            });
            self.active_right_tab_id = Some(id.clone());
            self.sync_inspector_tab_from_active_right_tab();
            match &new_kind {
                RightTabKind::Files => {
                    let _ = self.refresh_workspace_dir(None);
                }
                RightTabKind::Changes => {
                    let _ = self.refresh_active_diff();
                }
                RightTabKind::Browser { .. } => {
                    self.activate_active_browser_right_tab();
                }
                RightTabKind::SideChat { .. } => {
                    self.seed_side_chat_defaults_from_composer();
                }
                _ => {}
            }
            Some(id)
        }
    }

    /// Opens the Right Sidebar directly to the Changes tab, optionally scoping to a turn & highlighting a file (`2h`, `#15`).
    pub fn open_changes_for_file(&mut self, path: Option<String>)
    {
        self.diff_selected_file = path;
        let _ = self.open_right_tool(InspectorTab::Diff);
        let _ = self.refresh_active_diff();
    }

    pub fn open_changes_for_turn(&mut self, turn_id: String, path: Option<String>)
    {
        self.diff_scope = GitDiffScope::LastTurn;
        self.diff_target_turn_id = Some(turn_id);
        self.diff_selected_file = path.clone();
        let _ = self.open_right_tool(InspectorTab::Diff);
        let _ = self.refresh_active_diff();

        // Fallback to `Uncommitted` (which covers untracked, unstaged, and staged edits) if `LastTurn`
        // has no diff content for the clicked file (for example, legacy turns without stored patches).
        let missing_target = match path.as_deref() {
            Some(target) => {
                let norm = target.replace('\\', "/");
                let norm = norm.trim_start_matches("./");
                self.diff_patch.trim().is_empty() || !self.diff_files.iter().any(|f| f.path.replace('\\', "/").trim_start_matches("./") == norm)
            }
            None => self.diff_patch.trim().is_empty() && self.diff_files.is_empty(),
        };
        if missing_target {
            self.diff_scope = GitDiffScope::Uncommitted;
            self.diff_target_turn_id = None;
            self.diff_selected_file = path;
            let _ = self.refresh_active_diff();
        }
    }
}
