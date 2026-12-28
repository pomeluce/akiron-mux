//! Browser input dispatch (CEF control & CDP), DOM hover overlay, and Pick Element inspector.

use std::time::{Duration, Instant};

use akmux_protocol::*;
use serde_json::json;

use super::types::{BrowserError, BrowserResult};
use super::BrowserManager;
use crate::browser_runtime::build_cdp_key_events;

impl BrowserManager
{
    pub async fn dispatch_input(&self, session_id: &str, input: BrowserInputEvent) -> BrowserResult<()>
    {
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            (st.cef_ctrl.clone(), st.cdp.clone())
        };
        if let Some(ctrl) = cef_ctrl {
            let payload = match input {
                BrowserInputEvent::MouseClick { x, y, button } => json!({
                    "op": "mouse_click",
                    "x": x,
                    "y": y,
                    "button": button.unwrap_or_else(|| "left".into()),
                }),
                BrowserInputEvent::MouseMove { x, y } => json!({ "op": "mouse_move", "x": x, "y": y }),
                BrowserInputEvent::MouseWheel { x, y, delta_x, delta_y } => json!({
                    "op": "mouse_wheel",
                    "x": x,
                    "y": y,
                    "delta_x": delta_x,
                    "delta_y": delta_y,
                }),
                BrowserInputEvent::KeyDown { key, text } => json!({ "op": "key_down", "key": key, "text": text }),
                BrowserInputEvent::InsertText { text } => json!({ "op": "insert_text", "text": text }),
            };
            let _ = ctrl.call(payload).await?;
            return Ok(());
        }
        let Some(cdp) = cdp else {
            return Ok(());
        };
        match input {
            BrowserInputEvent::MouseClick { x, y, button } => {
                let btn = button.unwrap_or_else(|| "left".into());
                cdp.call(
                    "Input.dispatchMouseEvent",
                    json!({ "type": "mousePressed", "x": x, "y": y, "button": btn, "clickCount": 1 }),
                )
                .await?;
                cdp.call(
                    "Input.dispatchMouseEvent",
                    json!({ "type": "mouseReleased", "x": x, "y": y, "button": btn, "clickCount": 1 }),
                )
                .await?;
            }
            BrowserInputEvent::MouseMove { x, y } => {
                cdp.call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y })).await?;
            }
            BrowserInputEvent::MouseWheel { x, y, delta_x, delta_y } => {
                cdp.call(
                    "Input.dispatchMouseEvent",
                    json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": delta_x, "deltaY": delta_y }),
                )
                .await?;
            }
            BrowserInputEvent::KeyDown { key, text } => {
                for ev in build_cdp_key_events(&key, text.as_deref()) {
                    cdp.call("Input.dispatchKeyEvent", ev).await?;
                }
            }
            BrowserInputEvent::InsertText { text } => {
                if !text.is_empty() {
                    cdp.call("Input.insertText", json!({ "text": text })).await?;
                }
            }
        }
        Ok(())
    }

    /// Highlights the DOM element under `(x, y)` in real time while Pick Element mode is active
    /// and returns its exact bounding box + selector so GPUI also draws a crisp highlight overlay (`#5`).
    pub async fn hover_element(&self, session_id: &str, x: f64, y: f64) -> BrowserResult<Option<BrowserElementPick>>
    {
        if !x.is_finite() || !y.is_finite() {
            return Ok(None);
        }
        self.reattach_cef_cdp_to_active_tab(session_id, false).await;
        let rt = self.get_runtime(session_id)?;
        let cdp = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            st.cdp.clone()
        };
        let Some(cdp) = cdp else {
            return Ok(None);
        };
        let expr = format!(
            r#"(() => {{
                let ov = document.getElementById('__akmux_pick_overlay');
                if (ov) ov.style.display = 'none';
                const deepPick = (px, py) => {{
                    let cur = document.elementFromPoint(px, py);
                    let guard = 0;
                    while (cur && cur.shadowRoot && guard++ < 8) {{
                        const inner = cur.shadowRoot.elementFromPoint(px, py);
                        if (!inner || inner === cur) break;
                        cur = inner;
                    }}
                    return cur;
                }};
                const el = deepPick({x}, {y});
                if (!el || el === document.documentElement) return null;
                const rect = el.getBoundingClientRect();
                const z = parseFloat(document.documentElement.style.zoom) || 1;
                const idPart = el.id ? '#' + el.id : '';
                const clsPart = (typeof el.className === 'string' && el.className.trim())
                    ? '.' + el.className.trim().split(/\s+/).slice(0, 2).join('.')
                    : '';
                const selector = el.tagName.toLowerCase() + idPart + clsPart;
                try {{
                    if (!ov) {{
                        ov = document.createElement('div');
                        ov.id = '__akmux_pick_overlay';
                        ov.style.cssText = 'position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #0285ff;background:rgba(2,133,255,0.16);border-radius:4px;box-sizing:border-box;transition:all 35ms ease-out;';
                        const lbl = document.createElement('div');
                        lbl.id = '__akmux_pick_label';
                        lbl.style.cssText = 'position:absolute;top:-22px;left:-2px;background:#0285ff;color:#fff;font:600 11px/16px system-ui,sans-serif;padding:2px 6px;border-radius:4px;white-space:nowrap;max-width:280px;overflow:hidden;text-overflow:ellipsis;';
                        ov.appendChild(lbl);
                        (document.documentElement || document.body).appendChild(ov);
                    }}
                    ov.style.display = 'block';
                    ov.style.left = (rect.left / z) + 'px';
                    ov.style.top = (rect.top / z) + 'px';
                    ov.style.width = Math.max(rect.width / z, 4) + 'px';
                    ov.style.height = Math.max(rect.height / z, 4) + 'px';
                    const lbl = document.getElementById('__akmux_pick_label');
                    if (lbl) {{
                        lbl.textContent = selector;
                        lbl.style.top = ((rect.top / z) < 26) ? ((rect.height / z) + 4) + 'px' : '-22px';
                    }}
                }} catch (_) {{}}
                return {{
                    url: location.href,
                    selector,
                    tag_name: el.tagName.toLowerCase(),
                    text: (el.innerText || el.getAttribute?.('aria-label') || el.getAttribute?.('placeholder') || '').trim().slice(0, 96),
                    rect: [rect.left, rect.top, Math.max(rect.width, 4), Math.max(rect.height, 4)],
                    styles: {{}}
                }};
            }})()"#
        );
        match cdp
            .call_with_timeout("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true }), Duration::from_millis(450))
            .await
        {
            Ok(res) => {
                if let Some(val) = res.pointer("/result/value") {
                    if let Ok(pick) = serde_json::from_value::<BrowserElementPick>(val.clone()) {
                        return Ok(Some(pick));
                    }
                }
            }
            Err(_) => {
                if let Ok(mut st) = rt.lock() {
                    st.cdp_needs_reattach = true;
                }
            }
        }
        Ok(None)
    }

    pub async fn clear_hover_highlight(&self, session_id: &str) -> BrowserResult<()>
    {
        let rt = self.get_runtime(session_id)?;
        let cdp = rt.lock().ok().and_then(|st| st.cdp.clone());
        if let Some(cdp) = cdp {
            let _ = cdp
                .call_with_timeout(
                    "Runtime.evaluate",
                    json!({ "expression": "document.getElementById('__akmux_pick_overlay')?.remove()" }),
                    Duration::from_millis(450),
                )
                .await;
        }
        Ok(())
    }

    pub async fn pick_element(&self, session_id: &str, x: f64, y: f64) -> BrowserResult<BrowserElementPick>
    {
        self.reattach_cef_cdp_to_active_tab(session_id, false).await;
        let rt = self.get_runtime(session_id)?;
        let (cdp, url) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            let u = st
                .info
                .tabs
                .iter()
                .find(|t| t.active)
                .or_else(|| st.info.tabs.first())
                .map(|t| t.url.clone())
                .unwrap_or_default();
            (st.cdp.clone(), u)
        };
        if let Some(cdp) = cdp {
            let expr = format!(
                r#"(() => {{
                    const ov = document.getElementById('__akmux_pick_overlay');
                    if (ov) ov.remove();
                    const deepPick = (px, py) => {{
                        let cur = document.elementFromPoint(px, py);
                        let guard = 0;
                        while (cur && cur.shadowRoot && guard++ < 8) {{
                            const inner = cur.shadowRoot.elementFromPoint(px, py);
                            if (!inner || inner === cur) break;
                            cur = inner;
                        }}
                        return cur;
                    }};
                    const el = deepPick({x}, {y});
                    if (!el) return null;
                    const rect = el.getBoundingClientRect();
                    const cs = window.getComputedStyle(el);
                    const idPart = el.id ? '#' + el.id : '';
                    const clsPart = (typeof el.className === 'string' && el.className.trim())
                        ? '.' + el.className.trim().split(/\s+/).slice(0, 2).join('.')
                        : '';
                    return {{
                        url: location.href,
                        selector: el.tagName.toLowerCase() + idPart + clsPart,
                        tag_name: el.tagName.toLowerCase(),
                        text: (el.innerText || el.getAttribute?.('aria-label') || '').trim().slice(0, 160),
                        rect: [rect.left, rect.top, Math.max(rect.width, 4), Math.max(rect.height, 4)],
                        styles: {{ color: cs.color, backgroundColor: cs.backgroundColor, fontSize: cs.fontSize }}
                    }};
                }})()"#
            );
            let first_try = cdp
                .call_with_timeout("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true }), Duration::from_secs(2))
                .await;
            let res = match first_try {
                Ok(v) => Ok(v),
                Err(_) => {
                    self.reattach_cef_cdp_to_active_tab(session_id, true).await;
                    let retry_cdp = rt.lock().ok().and_then(|st| st.cdp.clone());
                    if let Some(rcdp) = retry_cdp {
                        rcdp.call_with_timeout("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true }), Duration::from_secs(2))
                            .await
                    } else {
                        Err(BrowserError::Cdp("CDP target unavailable".into()))
                    }
                }
            }?;
            if let Some(val) = res.pointer("/result/value") {
                if let Ok(pick) = serde_json::from_value::<BrowserElementPick>(val.clone()) {
                    return Ok(pick);
                }
            }
        }
        Ok(BrowserElementPick {
            url,
            selector: "body".into(),
            tag_name: "body".into(),
            text: String::new(),
            rect: [x, y, 0.0, 0.0],
            styles: serde_json::Map::new(),
        })
    }
}
