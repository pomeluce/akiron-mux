//! Async browser input, element-picker hover/pick, and key-mapping helpers (`#2`, `C2`).

use akmux_protocol::{BrowserDispatchInputParams, BrowserInputEvent, BrowserPointParams, BrowserViewportPreset, RpcRequest, RpcResponse};
use gpui_kit::*;

use crate::browser_viewport::map_canvas_point_to_viewport;
use crate::i18n;
use crate::state::ToastLevel;
use crate::ui::AkironMuxApp;

pub(super) fn map_gpui_key_to_cdp(key: &str) -> Option<&'static str>
{
    match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => Some("Enter"),
        "backspace" => Some("Backspace"),
        "delete" => Some("Delete"),
        "tab" => Some("Tab"),
        "escape" => Some("Escape"),
        "up" => Some("ArrowUp"),
        "down" => Some("ArrowDown"),
        "left" => Some("ArrowLeft"),
        "right" => Some("ArrowRight"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        "space" | " " => Some("Space"),
        _ => None,
    }
}

impl AkironMuxApp
{
    /// Single-flight, latest-wins async DOM hover probe on background executor so Pick Element
    /// can NEVER block the GPUI main UI thread or queue stale mouse moves (`#2`).
    pub(in crate::ui) fn schedule_browser_hover(&mut self, vx: f64, vy: f64, cx: &mut Context<Self>)
    {
        if !self.state.browser_pick_mode {
            return;
        }
        if self.browser_hover_in_flight {
            self.browser_hover_pending_pt = Some((vx, vy));
            return;
        }
        let Some(client) = self.state.active_client() else {
            return;
        };
        let Some(sid) = self.state.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return;
        };
        self.browser_hover_in_flight = true;
        self.browser_hover_pending_pt = None;
        self.last_browser_hover_at = Some(std::time::Instant::now());
        self.browser_hover_seq = self.browser_hover_seq.wrapping_add(1);
        let seq = self.browser_hover_seq;

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { client.call(RpcRequest::BrowserHoverElement(BrowserPointParams { session_id: sid, x: vx, y: vy })) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.browser_hover_in_flight = false;
                if app.state.browser_pick_mode && app.browser_hover_seq == seq {
                    if let Ok(RpcResponse::BrowserElementHover(hovered)) = res {
                        app.state.browser_hovered_element = hovered.map(|b| *b);
                        cx.notify();
                    }
                    if let Some((nx, ny)) = app.browser_hover_pending_pt.take() {
                        app.schedule_browser_hover(nx, ny, cx);
                    }
                } else {
                    app.browser_hover_pending_pt = None;
                }
            });
        })
        .detach();
    }

    /// Immediately clears local hover state & cancels in-flight probes, then removes the DOM overlay asynchronously (`#2`).
    pub(in crate::ui) fn clear_browser_hover_async(&mut self, cx: &mut Context<Self>)
    {
        self.state.browser_hovered_element = None;
        self.browser_hover_pending_pt = None;
        self.browser_hover_seq = self.browser_hover_seq.wrapping_add(1);
        let Some(client) = self.state.active_client() else {
            return;
        };
        let Some(sid) = self.state.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return;
        };
        cx.background_executor()
            .spawn(async move {
                let _ = client.call(RpcRequest::BrowserClearHover { session_id: sid });
            })
            .detach();
    }

    /// Runs `BrowserPickElement` on the background executor so clicking an element never freezes the UI (`#2`).
    pub(in crate::ui) fn pick_browser_element_async(&mut self, vx: f64, vy: f64, cx: &mut Context<Self>)
    {
        self.browser_hover_pending_pt = None;
        self.browser_hover_seq = self.browser_hover_seq.wrapping_add(1);
        let Some(client) = self.state.active_client() else {
            return;
        };
        let Some(sid) = self.state.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { client.call(RpcRequest::BrowserPickElement(BrowserPointParams { session_id: sid, x: vx, y: vy })) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match res {
                    Ok(RpcResponse::BrowserElementPick(pick)) => {
                        app.state.apply_picked_browser_element(*pick);
                    }
                    Err(err) => {
                        let msg = i18n::format_user_error(&err, app.state.language);
                        app.state.push_toast(ToastLevel::Error, msg);
                    }
                    Ok(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Dispatches browser mouse/wheel/keyboard input in strict FIFO order on the background
    /// executor so remote/WSL browser interaction never blocks the GPUI UI thread (`C2`).
    pub(in crate::ui) fn dispatch_browser_input_async(&mut self, input: BrowserInputEvent, cx: &mut Context<Self>)
    {
        if self.state.browser_session.is_none() {
            return;
        }
        match (&input, self.browser_input_queue.back_mut()) {
            (BrowserInputEvent::MouseMove { x, y }, Some(BrowserInputEvent::MouseMove { x: bx, y: by })) => {
                *bx = *x;
                *by = *y;
            }
            (
                BrowserInputEvent::MouseWheel { x, y, delta_x, delta_y },
                Some(BrowserInputEvent::MouseWheel {
                    x: bx,
                    y: by,
                    delta_x: bdx,
                    delta_y: bdy,
                }),
            ) => {
                *bx = *x;
                *by = *y;
                *bdx += *delta_x;
                *bdy += *delta_y;
            }
            _ => {
                if self.browser_input_queue.len() >= 64 {
                    self.browser_input_queue.pop_front();
                }
                self.browser_input_queue.push_back(input);
            }
        }
        if !self.browser_input_in_flight {
            self.pump_browser_input_queue(cx);
        }
    }

    fn pump_browser_input_queue(&mut self, cx: &mut Context<Self>)
    {
        let Some(input) = self.browser_input_queue.pop_front() else {
            self.browser_input_in_flight = false;
            return;
        };
        let Some(client) = self.state.active_client() else {
            self.browser_input_queue.clear();
            self.browser_input_in_flight = false;
            return;
        };
        let Some(sid) = self.state.browser_session.as_ref().map(|s| s.session_id.clone()) else {
            self.browser_input_queue.clear();
            self.browser_input_in_flight = false;
            return;
        };
        self.browser_input_in_flight = true;
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { client.call(RpcRequest::BrowserDispatchInput(BrowserDispatchInputParams { session_id: sid, input })) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.browser_input_in_flight = false;
                app.pump_browser_input_queue(cx);
            });
        })
        .detach();
    }

    pub(super) fn map_browser_event_point(&self, pos: Point<Pixels>, viewport: BrowserViewportPreset) -> Option<(f64, f64)>
    {
        let b = self.browser_canvas_bounds.lock().ok().and_then(|g| *g)?;
        let local_x = f64::from(f32::from(pos.x - b.origin.x));
        let local_y = f64::from(f32::from(pos.y - b.origin.y));
        let w = f64::from(f32::from(b.size.width));
        let h = f64::from(f32::from(b.size.height));
        Some(map_canvas_point_to_viewport(local_x, local_y, w, h, viewport))
    }
}
