//! Non-blocking asynchronous `Host` request dispatcher for periodic polling, background thread
//! revalidation, and high-frequency Host PTY writes/resizes (`C3`, `L2`).
//!
//! Ensures the GPUI render & 16ms timer loop never stalls on slow WSL / SSH / E2EE Hosts.

use akmux_protocol::*;
use base64::Engine;
use gpui_kit::*;

use super::AkironMuxApp;

/// Tracks in-flight background requests so periodic timers deduplicate automatically.
#[derive(Default)]
pub(in crate::ui) struct HostRequestDispatcher
{
    pub thread_sync_in_flight: bool,
    pub browser_diag_in_flight: bool,
    pub browser_dl_in_flight: bool,
}

impl AkironMuxApp
{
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
        self.host_dispatch.browser_diag_in_flight = true;
        let expected_host = self.state.active_host_id.clone();
        cx.spawn(async move |this, cx| {
            let sid_rpc = sid.clone();
            let res = cx
                .background_executor()
                .spawn(async move { client.call(RpcRequest::BrowserGetDiagnostics { session_id: sid_rpc }) })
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
                    let pinned = max_y <= 1.0 || (max_y + cur_y) <= 32.0 || app.state.pending_scroll_to_bottom || app.pending_scroll_restore.is_some_and(|s| s.pinned_to_bottom);
                    if app.state.merge_background_thread_refresh(*thread, pinned) {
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
}
