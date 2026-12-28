//! Browser page inspection & utilities: snapshot, JS evaluation, console diagnostics, find-in-page, zoom, PDF, and screenshots.

use std::time::Instant;

use akmux_protocol::*;
use base64::Engine;
use serde_json::{json, Value};

use super::types::{BrowserDiagnosticsTuple, BrowserError, BrowserResult};
use super::BrowserManager;
use crate::browser_runtime::ensure_private_dir;
use crate::storage::now_rfc3339;

impl BrowserManager
{
    pub async fn snapshot(&self, session_id: &str) -> BrowserResult<(String, String, Option<String>)>
    {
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
        let Some(cdp) = cdp else {
            return Ok((url, "(headless preview unavailable on this host)".into(), None));
        };
        let dom_res = cdp
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": "JSON.stringify({title: document.title, url: location.href, text: (document.body?.innerText || '').slice(0, 4000)})",
                    "returnByValue": true
                }),
            )
            .await
            .ok();
        let summary = dom_res
            .and_then(|v| v.pointer("/result/value").and_then(Value::as_str).map(ToOwned::to_owned))
            .unwrap_or_default();
        let shot = cdp
            .call("Page.captureScreenshot", json!({ "format": "png" }))
            .await
            .ok()
            .and_then(|v| v.get("data").and_then(Value::as_str).map(ToOwned::to_owned));
        Ok((url, akmux_config::core::redaction::redact_text(&summary), shot))
    }

    pub async fn eval_js(&self, session_id: &str, expression: &str) -> BrowserResult<String>
    {
        let rt = self.get_runtime(session_id)?;
        let cdp = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            st.cdp.clone()
        };
        let Some(cdp) = cdp else {
            return Err(BrowserError::Cdp("no live CDP connection".into()));
        };
        let res = cdp
            .call("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }))
            .await?;
        let val = res.pointer("/result/value").cloned().unwrap_or(Value::Null);
        Ok(akmux_config::core::redaction::redact_text(&val.to_string()))
    }

    pub fn diagnostics(&self, session_id: &str) -> BrowserResult<BrowserDiagnosticsTuple>
    {
        let rt = self.get_runtime(session_id)?;
        let st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
        let active_tab = st.info.tabs.iter().find(|t| t.active).or_else(|| st.info.tabs.first());
        let title = active_tab.map(|t| t.title.clone()).filter(|s| !s.trim().is_empty());
        let url = active_tab.map(|t| t.url.clone()).filter(|s| !s.trim().is_empty());
        Ok((st.console_entries.clone(), st.network_errors.clone(), st.latest_frame_base64.clone(), title, url))
    }

    pub async fn find_in_page(&self, session_id: &str, query: &str, forward: bool) -> BrowserResult<(u32, u32)>
    {
        let rt = self.get_runtime(session_id)?;
        let q = query.trim().to_owned();
        let (cdp, step_index) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            if q.is_empty() {
                st.find_query.clear();
                st.find_index = 0;
            } else if st.find_query != q {
                st.find_query = q.clone();
                st.find_index = 0;
            } else if forward {
                st.find_index = st.find_index.saturating_add(1);
            } else {
                st.find_index = st.find_index.saturating_sub(1);
            }
            (st.cdp.clone(), st.find_index)
        };
        let Some(cdp) = cdp else {
            return Ok((0, 0));
        };
        let q_json = serde_json::to_string(&q).unwrap_or_else(|_| "\"\"".into());
        let expr = format!(
            r#"(() => {{
                const prev = document.querySelectorAll('mark[data-akmux-find]');
                prev.forEach(m => {{ const p = m.parentNode; if (p) {{ p.replaceChild(document.createTextNode(m.textContent || ''), m); p.normalize(); }} }});
                const q = {q_json};
                if (!q) return {{ active: 0, total: 0 }};
                const lowerQ = q.toLowerCase();
                const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
                const nodes = [];
                let n;
                while ((n = walker.nextNode())) {{
                    if (n.nodeValue && n.nodeValue.toLowerCase().includes(lowerQ) && n.parentElement && !['SCRIPT','STYLE','NOSCRIPT'].includes(n.parentElement.tagName)) {{
                        nodes.push(n);
                    }}
                }}
                const marks = [];
                for (const node of nodes) {{
                    const text = node.nodeValue || '';
                    const lower = text.toLowerCase();
                    let pos = 0;
                    const frag = document.createDocumentFragment();
                    while (true) {{
                        const idx = lower.indexOf(lowerQ, pos);
                        if (idx === -1) break;
                        if (idx > pos) frag.appendChild(document.createTextNode(text.slice(pos, idx)));
                        const mark = document.createElement('mark');
                        mark.setAttribute('data-akmux-find', '1');
                        mark.style.background = '#fde047';
                        mark.style.color = '#111';
                        mark.textContent = text.slice(idx, idx + q.length);
                        marks.push(mark);
                        frag.appendChild(mark);
                        pos = idx + q.length;
                    }}
                    if (pos < text.length) frag.appendChild(document.createTextNode(text.slice(pos)));
                    if (node.parentNode) node.parentNode.replaceChild(frag, node);
                }}
                if (marks.length === 0) return {{ active: 0, total: 0 }};
                const targetIdx = {step_index} % marks.length;
                const active = marks[targetIdx];
                active.style.background = '#fb923c';
                active.scrollIntoView({{ block: 'center', behavior: 'instant' }});
                return {{ active: targetIdx + 1, total: marks.length }};
            }})()"#
        );
        let res = cdp.call("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true })).await?;
        let active = res.pointer("/result/value/active").and_then(Value::as_u64).unwrap_or(0) as u32;
        let total = res.pointer("/result/value/total").and_then(Value::as_u64).unwrap_or(0) as u32;
        Ok((active, total))
    }

    pub async fn set_zoom(&self, session_id: &str, zoom_factor: f64) -> BrowserResult<()>
    {
        let clamped = zoom_factor.clamp(0.5, 2.5);
        let rt = self.get_runtime(session_id)?;
        let (cef_ctrl, cdp) = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.zoom_factor = clamped;
            st.last_activity = Instant::now();
            (st.cef_ctrl.clone(), st.cdp.clone())
        };
        if let Some(ctrl) = cef_ctrl {
            let _ = ctrl.call(json!({ "op": "set_zoom", "zoom_factor": clamped })).await;
        } else if let Some(cdp) = cdp {
            let expr = format!("document.documentElement.style.zoom = '{}'", clamped);
            let _ = cdp.call("Runtime.evaluate", json!({ "expression": expr })).await;
        }
        Ok(())
    }

    pub async fn print_to_pdf(&self, session_id: &str) -> BrowserResult<BrowserDownloadEntry>
    {
        let rt = self.get_runtime(session_id)?;
        let cdp = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            st.cdp.clone()
        };
        let dl_root = self
            .inner
            .downloads_root
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| self.inner.profiles_root.join("downloads"));
        ensure_private_dir(&dl_root)?;
        let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let suffix: String = uuid::Uuid::new_v4().simple().to_string().chars().take(6).collect();
        let file_name = format!("page-{ts}-{suffix}.pdf");
        let path = dl_root.join(&file_name);
        let bytes = if let Some(cdp) = cdp {
            let res = cdp.call("Page.printToPDF", json!({ "printBackground": true })).await?;
            let b64 = res
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| BrowserError::Cdp("Page.printToPDF returned no data".into()))?;
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| BrowserError::Cdp(format!("invalid PDF base64: {e}")))?
        } else {
            b"%PDF-1.4\n% AkironMux stub PDF\n".to_vec()
        };
        std::fs::write(&path, &bytes)?;
        let entry = BrowserDownloadEntry {
            id: format!("dl-{}", uuid::Uuid::new_v4()),
            file_name,
            path: path.to_string_lossy().into_owned(),
            size_bytes: bytes.len() as u64,
            created_at: now_rfc3339(),
        };
        self.record_download(entry.clone());
        Ok(entry)
    }

    pub async fn capture_screenshot(&self, session_id: &str, full_page: bool) -> BrowserResult<BrowserDownloadEntry>
    {
        let rt = self.get_runtime(session_id)?;
        let cdp = {
            let mut st = rt.lock().map_err(|_| BrowserError::Invalid("browser session lock poisoned".into()))?;
            st.last_activity = Instant::now();
            st.cdp.clone()
        };
        let dl_root = self
            .inner
            .downloads_root
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| self.inner.profiles_root.join("downloads"));
        ensure_private_dir(&dl_root)?;
        let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let suffix: String = uuid::Uuid::new_v4().simple().to_string().chars().take(6).collect();
        let file_name = format!("screenshot-{ts}-{suffix}.png");
        let path = dl_root.join(&file_name);
        let bytes = if let Some(cdp) = cdp {
            let res = cdp.call("Page.captureScreenshot", json!({ "format": "png", "captureBeyondViewport": full_page })).await?;
            let b64 = res
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| BrowserError::Cdp("Page.captureScreenshot returned no data".into()))?;
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| BrowserError::Cdp(format!("invalid PNG base64: {e}")))?
        } else {
            vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]
        };
        std::fs::write(&path, &bytes)?;
        let entry = BrowserDownloadEntry {
            id: format!("dl-{}", uuid::Uuid::new_v4()),
            file_name,
            path: path.to_string_lossy().into_owned(),
            size_bytes: bytes.len() as u64,
            created_at: now_rfc3339(),
        };
        self.record_download(entry.clone());
        Ok(entry)
    }
}
