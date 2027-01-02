//! Non-blocking asynchronous `Host` request dispatcher for periodic polling, background thread
//! revalidation, and high-frequency Host PTY writes/resizes (`C3`, `L2`).
//!
//! Ensures the GPUI render & 16ms timer loop never stalls on slow WSL / SSH / E2EE Hosts.

use std::collections::{HashMap, HashSet};

use akmux_protocol::*;
use base64::Engine;
use gpui_kit::*;

use super::AkironMuxApp;

/// Tracks in-flight background requests so periodic timers and UI triggers deduplicate automatically (`A3`).
#[derive(Default)]
pub(in crate::ui) struct HostRequestDispatcher
{
    pub thread_sync_in_flight: bool,
    pub diff_refresh_in_flight: bool,
    pub browser_diag_in_flight: bool,
    pub browser_dl_in_flight: bool,
    pub terminal_opening_ptys: HashSet<String>,
    pub terminal_failed_ptys: HashMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum BrowserNavAction
{
    Back,
    Forward,
    Reload,
}

impl AkironMuxApp
{
    /// Refreshes active Git Diff off the GPUI UI thread so slow remote Hosts never stall rendering (`A3`).
    pub(in crate::ui) fn spawn_refresh_active_diff_async(&mut self, cx: &mut Context<Self>)
    {
        if self.host_dispatch.diff_refresh_in_flight {
            return;
        }
        let Some(client) = self.state.active_client() else {
            return;
        };
        let Some(cwd) = self.state.active_cwd() else {
            return;
        };
        let expected_host = self.state.active_host_id.clone();
        let expected_scope = self.state.diff_scope.clone();
        let thread_id = self.state.active_thread.as_ref().map(|t| t.summary.id.clone());
        let turn_id = self.state.diff_target_turn_id.clone();
        self.host_dispatch.diff_refresh_in_flight = true;

        cx.spawn(async move |this, cx| {
            let scope_rpc = expected_scope.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    client.call(RpcRequest::GetGitDiff(GetGitDiffParams {
                        cwd,
                        scope: scope_rpc,
                        thread_id,
                        turn_id,
                    }))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.host_dispatch.diff_refresh_in_flight = false;
                if app.state.active_host_id != expected_host || app.state.diff_scope != expected_scope {
                    return;
                }
                if let Ok(resp) = app.state.record_error(res) {
                    app.state.apply_git_diff_response(resp);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Dispatches Browser back/forward/reload off the GPUI UI thread and refreshes diagnostics (`A3`).
    pub(in crate::ui) fn spawn_browser_nav_action_async(&mut self, action: BrowserNavAction, cx: &mut Context<Self>)
    {
        let Some(client) = self.state.active_client() else {
            return;
        };
        let Some(sid) = self.state.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return;
        };
        let expected_host = self.state.active_host_id.clone();
        let require_screencast = self.state.browser_requires_remote_screencast();
        let req = match action {
            BrowserNavAction::Back => RpcRequest::BrowserGoBack { session_id: sid.clone() },
            BrowserNavAction::Forward => RpcRequest::BrowserGoForward { session_id: sid.clone() },
            BrowserNavAction::Reload => RpcRequest::BrowserReload { session_id: sid.clone() },
        };
        cx.spawn(async move |this, cx| {
            let sid_diag = sid.clone();
            let (nav_res, diag_res) = cx
                .background_executor()
                .spawn(async move {
                    let r = client.call(req);
                    let d = if r.is_ok() {
                        Some(client.call(RpcRequest::BrowserGetDiagnostics {
                            session_id: sid_diag,
                            require_screencast,
                        }))
                    } else {
                        None
                    };
                    (r, d)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.active_host_id != expected_host {
                    return;
                }
                let same_session = app.state.browser_session.as_ref().is_some_and(|s| s.session_id == sid);
                if let Ok(RpcResponse::BrowserSession(sess)) = app.state.record_error(nav_res) {
                    if same_session {
                        app.state.browser_session = Some(*sess);
                    }
                }
                if let Some(d_res) = diag_res {
                    if app.state.browser_session.as_ref().is_some_and(|s| s.session_id == sid) {
                        app.state.apply_browser_diagnostics_result(d_res);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Polls `BrowserGetDiagnostics` on a background executor with in-flight deduplication (`L2`).
    pub(in crate::ui) fn spawn_browser_diagnostics_poll(&mut self, cx: &mut Context<Self>)
    {
        if self.host_dispatch.browser_diag_in_flight {
            return;
        }
        let Some(client) = self.state.active_client() else {
            return;
        };
        let Some(sid) = self.state.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return;
        };
        let require_screencast = self.state.browser_requires_remote_screencast();
        self.host_dispatch.browser_diag_in_flight = true;
        let expected_host = self.state.active_host_id.clone();
        cx.spawn(async move |this, cx| {
            let sid_rpc = sid.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    client.call(RpcRequest::BrowserGetDiagnostics {
                        session_id: sid_rpc,
                        require_screencast,
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.host_dispatch.browser_diag_in_flight = false;
                if app.state.active_host_id != expected_host {
                    return;
                }
                if app.state.browser_session.as_ref().is_some_and(|s| s.session_id == sid) {
                    app.state.apply_browser_diagnostics_result(res);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Polls `GetBrowserRuntimeStatus` on a background executor while a runtime download is active (`L2`).
    pub(in crate::ui) fn spawn_browser_runtime_poll(&mut self, cx: &mut Context<Self>)
    {
        if self.host_dispatch.browser_dl_in_flight {
            return;
        }
        let Some(client) = self.state.active_client() else {
            return;
        };
        self.host_dispatch.browser_dl_in_flight = true;
        let expected_host = self.state.active_host_id.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { client.call(RpcRequest::GetBrowserRuntimeStatus) }).await;
            let _ = this.update(cx, |app, cx| {
                app.host_dispatch.browser_dl_in_flight = false;
                if app.state.active_host_id != expected_host {
                    return;
                }
                let _ = app.state.apply_browser_runtime_status_result(res);
                cx.notify();
            });
        })
        .detach();
    }

    /// Revalidates an active thread in the background without flicker or UI blocking (`#1`, v3.7).
    pub(in crate::ui) fn spawn_silent_thread_revalidation(&mut self, thread_id: &str, cx: &mut Context<Self>)
    {
        if self.host_dispatch.thread_sync_in_flight {
            self.state.active_thread_needs_refresh = true;
            return;
        }
        let Some(client) = self.state.active_client() else {
            return;
        };
        self.host_dispatch.thread_sync_in_flight = true;
        self.state.active_thread_needs_refresh = false;
        let expected_gen = self.state.active_thread_mutation_gen;
        let tid = thread_id.to_owned();
        cx.spawn(async move |this, cx| {
            let tid_rpc = tid.clone();
            let res = cx
                .background_executor()
                .spawn(async move { client.call(RpcRequest::GetThread { thread_id: tid_rpc }) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.host_dispatch.thread_sync_in_flight = false;
                if let Ok(RpcResponse::Thread(thread)) = res {
                    let max_y = f32::from(app.timeline_scroll_handle.max_offset().y);
                    let cur_y = f32::from(app.timeline_scroll_handle.offset().y);
                    let pinned = max_y <= 1.0
                        || (max_y + cur_y) <= 32.0
                        || app.state.pending_scroll_to_bottom
                        || app.scroll_to_bottom_settle_frames > 0
                        || app.pending_scroll_restore.is_some_and(|s| s.pinned_to_bottom);
                    if app.state.merge_background_thread_refresh_if_fresh(*thread, pinned, expected_gen) {
                        if app.state.pending_scroll_to_bottom {
                            app.pending_scroll_restore = None;
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Opens a Host PTY terminal off the GPUI UI thread so slow WSL / SSH / E2EE Hosts never stall
    /// rendering or enter a synchronous retry loop on failure.
    pub(in crate::ui) fn spawn_host_terminal_async(&mut self, pty_id: String, cols: u16, rows: u16, window: &mut Window, cx: &mut Context<Self>)
    {
        if self.state.terminal_sessions.contains_key(&pty_id)
            || self.host_dispatch.terminal_opening_ptys.contains(&pty_id)
            || self.host_dispatch.terminal_failed_ptys.contains_key(&pty_id)
        {
            return;
        }
        let Some(client) = self.state.active_client() else {
            return;
        };
        let expected_host = self.state.active_host_id.clone();
        let cwd = self.state.active_cwd();
        self.host_dispatch.terminal_opening_ptys.insert(pty_id.clone());

        cx.spawn_in(window, async move |this, cx| {
            let client_rpc = client.clone();
            let res = cx
                .background_executor()
                .spawn(async move { client_rpc.call(RpcRequest::OpenTerminalSession(OpenTerminalSessionParams { cwd, cols, rows })) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.host_dispatch.terminal_opening_ptys.remove(&pty_id);
                let tab_still_exists = app.state.has_terminal_tab_anywhere(&pty_id);
                match res {
                    Ok(RpcResponse::TerminalSession { session_id, shell_label, cwd }) => {
                        if app.state.active_host_id != expected_host || !tab_still_exists {
                            let client_close = client.clone();
                            cx.background_executor()
                                .spawn(async move {
                                    let _ = client_close.call(RpcRequest::CloseTerminalSession { session_id });
                                })
                                .detach();
                            return;
                        }
                        app.host_dispatch.terminal_failed_ptys.remove(&pty_id);
                        app.state.register_opened_host_terminal(&pty_id, expected_host, session_id, shell_label, cwd, (cols, rows));
                        if app
                            .state
                            .active_right_tab()
                            .is_some_and(|t| matches!(&t.kind, crate::state::RightTabKind::Terminal { pty_id: pid } if pid == &pty_id))
                        {
                            app.terminal_focus_handle.focus(window, cx);
                        }
                        cx.notify();
                    }
                    Ok(_) => {
                        let msg = crate::i18n::pick(
                            app.state.language,
                            "终端会话初始化响应异常，点击重试。",
                            "Unexpected terminal session response. Click to retry.",
                        );
                        app.host_dispatch.terminal_failed_ptys.insert(pty_id, msg.to_owned());
                        cx.notify();
                    }
                    Err(err) => {
                        if app.state.active_host_id != expected_host || !tab_still_exists {
                            return;
                        }
                        let msg = crate::i18n::format_user_error(&err, app.state.language);
                        app.host_dispatch.terminal_failed_ptys.insert(pty_id, msg.clone());
                        app.state.push_toast(crate::state::ToastLevel::Error, msg);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Dispatches a Host PTY write off the GPUI UI thread so terminal typing never blocks on remote Hosts (`L2`).
    pub(in crate::ui) fn dispatch_terminal_write_async(&self, pty_id: &str, bytes: &[u8], cx: &mut Context<Self>)
    {
        let Some(sess) = self.state.terminal_sessions.get(pty_id) else {
            return;
        };
        let Some(client) = self.state.clients.get(&sess.host_id).cloned() else {
            return;
        };
        let session_id = sess.session_id.clone();
        let data_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        cx.background_executor()
            .spawn(async move {
                let _ = client.call(RpcRequest::TerminalWrite(TerminalWriteParams { session_id, data_base64 }));
            })
            .detach();
    }

    /// Updates local terminal grid immediately and sends `TerminalResize` asynchronously off the UI thread (`L2`).
    pub(in crate::ui) fn dispatch_terminal_resize_async(&mut self, pty_id: &str, cols: usize, rows: usize, cx: &mut Context<Self>)
    {
        let Some((host_id, session_id)) = self.state.prepare_host_terminal_resize(pty_id, cols, rows) else {
            return;
        };
        let Some(client) = self.state.clients.get(&host_id).cloned() else {
            return;
        };
        let cols_u16 = cols.min(u16::MAX as usize) as u16;
        let rows_u16 = rows.min(u16::MAX as usize) as u16;
        cx.background_executor()
            .spawn(async move {
                let _ = client.call(RpcRequest::TerminalResize(TerminalResizeParams {
                    session_id,
                    cols: cols_u16,
                    rows: rows_u16,
                }));
            })
            .detach();
    }

    /// Executes batch thread archive / restore / permanent-delete off the GPUI render thread
    /// so spawning native Agent CLI subprocesses (`codex archive/delete`, `agy conversations clean`)
    /// never blocks UI interaction.
    pub(in crate::ui) fn spawn_batch_thread_action(&mut self, action: crate::ui::overlay_types::BatchThreadActionKind, thread_ids: Vec<String>, cx: &mut Context<Self>)
    {
        if thread_ids.is_empty() {
            return;
        }
        let Some(client) = self.state.active_client() else {
            return;
        };
        let expected_host = self.state.active_host_id.clone();
        cx.spawn(async move |this, cx| {
            let results: Vec<(String, Result<(), RpcError>)> = cx
                .background_executor()
                .spawn(async move {
                    let mut out = Vec::with_capacity(thread_ids.len());
                    for tid in thread_ids {
                        let req = match action {
                            crate::ui::overlay_types::BatchThreadActionKind::Archive => RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
                                thread_id: tid.clone(),
                                title: None,
                                pinned: None,
                                archived: Some(true),
                                permission_mode: None,
                                model: None,
                                reasoning_effort: None,
                            })),
                            crate::ui::overlay_types::BatchThreadActionKind::Restore => RpcRequest::UpdateThreadMeta(Box::new(UpdateThreadMetaParams {
                                thread_id: tid.clone(),
                                title: None,
                                pinned: None,
                                archived: Some(false),
                                permission_mode: None,
                                model: None,
                                reasoning_effort: None,
                            })),
                            crate::ui::overlay_types::BatchThreadActionKind::Delete => RpcRequest::DeleteThread(DeleteThreadParams {
                                thread_id: tid.clone(),
                                delete_native: true,
                            }),
                        };
                        let res = client.call(req).map(|_| ());
                        out.push((tid, res));
                    }
                    out
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.active_host_id != expected_host {
                    return;
                }
                let mut ok_count = 0usize;
                let mut fail_count = 0usize;
                let mut first_err: Option<RpcError> = None;
                for (tid, res) in results {
                    match res {
                        Ok(()) => {
                            ok_count += 1;
                            match action {
                                crate::ui::overlay_types::BatchThreadActionKind::Archive => app.state.apply_local_thread_meta_update(&tid, None, None, Some(true)),
                                crate::ui::overlay_types::BatchThreadActionKind::Restore => app.state.apply_local_thread_meta_update(&tid, None, None, Some(false)),
                                crate::ui::overlay_types::BatchThreadActionKind::Delete => app.state.apply_local_thread_deleted(&tid),
                            }
                        }
                        Err(err) => {
                            fail_count += 1;
                            if first_err.is_none() {
                                first_err = Some(err);
                            }
                        }
                    }
                }
                let lang = app.state.language;
                if ok_count > 0 && fail_count == 0 {
                    let msg = match (lang, action) {
                        (crate::i18n::Language::ZhCn, crate::ui::overlay_types::BatchThreadActionKind::Archive) => format!("已归档 {ok_count} 个会话"),
                        (crate::i18n::Language::English, crate::ui::overlay_types::BatchThreadActionKind::Archive) => format!("Archived {ok_count} conversation(s)"),
                        (crate::i18n::Language::ZhCn, crate::ui::overlay_types::BatchThreadActionKind::Restore) => format!("已恢复 {ok_count} 个会话"),
                        (crate::i18n::Language::English, crate::ui::overlay_types::BatchThreadActionKind::Restore) => format!("Restored {ok_count} conversation(s)"),
                        (crate::i18n::Language::ZhCn, crate::ui::overlay_types::BatchThreadActionKind::Delete) => format!("已永久删除 {ok_count} 个会话"),
                        (crate::i18n::Language::English, crate::ui::overlay_types::BatchThreadActionKind::Delete) => {
                            format!("Permanently deleted {ok_count} conversation(s)")
                        }
                    };
                    app.state.push_toast(crate::state::ToastLevel::Success, msg);
                } else if fail_count > 0 {
                    let err_detail = first_err.as_ref().map(|e| crate::i18n::format_user_error(e, lang)).unwrap_or_default();
                    let msg = match lang {
                        crate::i18n::Language::ZhCn => format!("成功 {ok_count} 个，失败 {fail_count} 个：{err_detail}"),
                        crate::i18n::Language::English => format!("{ok_count} succeeded, {fail_count} failed: {err_detail}"),
                    };
                    app.state.push_toast(crate::state::ToastLevel::Warning, msg);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
