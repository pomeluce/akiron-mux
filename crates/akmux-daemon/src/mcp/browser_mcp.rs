//! Scoped **Browser MCP Server** (`spec.md` §8.4 / PLAN Step 2.4).
//!
//! Exposes all 9 browser verification tools strictly isolated to one `(thread_id / worktree_id)` scope:
//! `browser_open`, `browser_navigate`, `browser_snapshot`, `browser_click`, `browser_type`,
//! `browser_scroll`, `browser_console_logs`, `browser_network_errors`, `browser_eval`.
//!
//! Re-validates the active tab's current URL against `scope.policy` before every read/input/eval
//! operation so post-redirect or link-click navigations cannot escape the allowlist.

use std::sync::Mutex;

use akmux_protocol::*;
use serde_json::{json, Value};

use crate::browser::{BrowserManager, BrowserSecurityPolicy};
use crate::drivers::BoxFuture;
use crate::mcp::McpToolHandler;

#[derive(Clone, Debug)]
pub struct BrowserMcpScope
{
    pub scope_id: String,
    pub project_id: Option<ProjectId>,
    pub worktree_id: Option<WorktreeId>,
    pub thread_id: ThreadId,
    pub policy: BrowserSecurityPolicy,
}

pub struct BrowserMcpServer
{
    manager: BrowserManager,
    scope: BrowserMcpScope,
    bound_session_id: Mutex<Option<String>>,
}

impl BrowserMcpServer
{
    pub fn new(manager: BrowserManager, scope: BrowserMcpScope) -> Self
    {
        Self {
            manager,
            scope,
            bound_session_id: Mutex::new(None),
        }
    }

    fn verify_session_scope(&self, requested_session_id: Option<&str>, check_current_origin: bool) -> Result<String, (i64, String)>
    {
        let bound = self.bound_session_id.lock().ok().and_then(|g| g.clone());
        match (bound, requested_session_id) {
            (Some(b), Some(req)) if req != b => Err((-32003, format!("scope violation: session `{req}` belongs to another thread/worktree"))),
            (Some(b), _) => {
                let info = self.manager.get_session_info(&b).map_err(|e| (-32002, e.to_string()))?;
                if info.human_takeover {
                    return Err((-32004, "browser session is currently paused under human Take Control".into()));
                }
                if check_current_origin {
                    let active_tab = info
                        .tabs
                        .iter()
                        .find(|t| t.active)
                        .or_else(|| info.tabs.first())
                        .ok_or_else(|| (-32005, "no active browser tab available for origin check".to_owned()))?;
                    self.scope.policy.check_navigation_allowed(&active_tab.url).map_err(|e| (-32005, e.to_string()))?;
                }
                Ok(b)
            }
            (None, Some(req)) => Err((-32003, format!("scope violation: session `{req}` is not bound to this thread/worktree"))),
            (None, None) => Err((-32002, "no browser session open in this scope; call browser_open first".into())),
        }
    }
}

impl McpToolHandler for BrowserMcpServer
{
    fn server_name(&self) -> &'static str
    {
        "akmux-browser-mcp"
    }

    fn list_tools(&self) -> Vec<Value>
    {
        vec![
            json!({ "name": "browser_open", "description": "Open or reuse the scoped Chromium browser session", "inputSchema": { "type": "object", "properties": { "url": { "type": "string" } } } }),
            json!({ "name": "browser_navigate", "description": "Navigate scoped browser tab to an allowed URL", "inputSchema": { "type": "object", "required": ["url"], "properties": { "session_id": { "type": "string" }, "url": { "type": "string" } } } }),
            json!({ "name": "browser_snapshot", "description": "Capture accessibility/DOM summary and screenshot", "inputSchema": { "type": "object", "properties": { "session_id": { "type": "string" } } } }),
            json!({ "name": "browser_click", "description": "Click at viewport coordinates (x, y)", "inputSchema": { "type": "object", "required": ["x", "y"], "properties": { "session_id": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" } } } }),
            json!({ "name": "browser_type", "description": "Type text into the focused element", "inputSchema": { "type": "object", "required": ["text"], "properties": { "session_id": { "type": "string" }, "text": { "type": "string" } } } }),
            json!({ "name": "browser_scroll", "description": "Scroll the viewport by (delta_x, delta_y)", "inputSchema": { "type": "object", "required": ["delta_y"], "properties": { "session_id": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "delta_x": { "type": "number" }, "delta_y": { "type": "number" } } } }),
            json!({ "name": "browser_console_logs", "description": "Read captured console logs and uncaught exceptions", "inputSchema": { "type": "object", "properties": { "session_id": { "type": "string" } } } }),
            json!({ "name": "browser_network_errors", "description": "Read captured failed network requests", "inputSchema": { "type": "object", "properties": { "session_id": { "type": "string" } } } }),
            json!({ "name": "browser_eval", "description": "Evaluate JavaScript in the page (requires explicit authorization)", "inputSchema": { "type": "object", "required": ["expression"], "properties": { "session_id": { "type": "string" }, "expression": { "type": "string" } } } }),
        ]
    }

    fn call_tool(&self, name: &str, args: Value) -> BoxFuture<'_, Result<Value, (i64, String)>>
    {
        let tool_name = name.to_owned();
        Box::pin(async move {
            let req_sid = args.get("session_id").and_then(Value::as_str);
            match tool_name.as_str() {
                "browser_open" => {
                    let url = args.get("url").and_then(Value::as_str).unwrap_or("about:blank");
                    self.scope.policy.check_navigation_allowed(url).map_err(|e| (-32005, e.to_string()))?;
                    let info = self
                        .manager
                        .open_session(
                            &self.scope.scope_id,
                            Some(url.to_owned()),
                            self.scope.project_id.clone(),
                            self.scope.worktree_id.clone(),
                            Some(self.scope.thread_id.clone()),
                        )
                        .await
                        .map_err(|e| (-32000, e.to_string()))?;
                    let _ = self.manager.set_agent_controlled(&info.session_id, true);
                    if let Ok(mut slot) = self.bound_session_id.lock() {
                        *slot = Some(info.session_id.clone());
                    }
                    Ok(json!({ "session_id": info.session_id, "scope_id": info.scope_id, "url": url }))
                }
                "browser_navigate" => {
                    let sid = self.verify_session_scope(req_sid, false)?;
                    let url = args.get("url").and_then(Value::as_str).ok_or((-32602, "missing required parameter `url`".into()))?;
                    self.scope.policy.check_navigation_allowed(url).map_err(|e| (-32005, e.to_string()))?;
                    let info = self.manager.navigate(&sid, url).await.map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({ "session_id": info.session_id, "url": url }))
                }
                "browser_snapshot" => {
                    let sid = self.verify_session_scope(req_sid, true)?;
                    let (url, dom_summary, png_b64) = self.manager.snapshot(&sid).await.map_err(|e| (-32000, e.to_string()))?;
                    let (console, net, _, _, _) = self.manager.diagnostics(&sid).map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({
                        "url": url,
                        "dom_summary": dom_summary,
                        "screenshot_png_base64": png_b64,
                        "console_errors_count": console.iter().filter(|c| c.level == BrowserConsoleLevel::Error).count(),
                        "network_errors_count": net.len()
                    }))
                }
                "browser_click" => {
                    let sid = self.verify_session_scope(req_sid, true)?;
                    let x = args.get("x").and_then(Value::as_f64).ok_or((-32602, "missing numeric `x`".into()))?;
                    let y = args.get("y").and_then(Value::as_f64).ok_or((-32602, "missing numeric `y`".into()))?;
                    self.manager
                        .dispatch_input(&sid, BrowserInputEvent::MouseClick { x, y, button: None })
                        .await
                        .map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({ "ok": true, "x": x, "y": y }))
                }
                "browser_type" => {
                    let sid = self.verify_session_scope(req_sid, true)?;
                    let text = args.get("text").and_then(Value::as_str).ok_or((-32602, "missing string `text`".into()))?;
                    self.manager
                        .dispatch_input(&sid, BrowserInputEvent::InsertText { text: text.to_owned() })
                        .await
                        .map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({ "ok": true, "typed_len": text.len() }))
                }
                "browser_scroll" => {
                    let sid = self.verify_session_scope(req_sid, true)?;
                    let x = args.get("x").and_then(Value::as_f64).unwrap_or(640.0);
                    let y = args.get("y").and_then(Value::as_f64).unwrap_or(400.0);
                    let delta_x = args.get("delta_x").and_then(Value::as_f64).unwrap_or(0.0);
                    let delta_y = args.get("delta_y").and_then(Value::as_f64).ok_or((-32602, "missing numeric `delta_y`".into()))?;
                    self.manager
                        .dispatch_input(&sid, BrowserInputEvent::MouseWheel { x, y, delta_x, delta_y })
                        .await
                        .map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({ "ok": true, "delta_x": delta_x, "delta_y": delta_y }))
                }
                "browser_console_logs" => {
                    let sid = self.verify_session_scope(req_sid, true)?;
                    let (logs, _, _, _, _) = self.manager.diagnostics(&sid).map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({ "console_logs": logs }))
                }
                "browser_network_errors" => {
                    let sid = self.verify_session_scope(req_sid, true)?;
                    let (_, errors, _, _, _) = self.manager.diagnostics(&sid).map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({ "network_errors": errors }))
                }
                "browser_eval" => {
                    if !self.scope.policy.allow_eval {
                        return Err((-32006, "browser_eval is disabled; explicit approval or policy allow_eval is required".into()));
                    }
                    let sid = self.verify_session_scope(req_sid, true)?;
                    let expr = args.get("expression").and_then(Value::as_str).ok_or((-32602, "missing string `expression`".into()))?;
                    let out = self.manager.eval_js(&sid, expr).await.map_err(|e| (-32000, e.to_string()))?;
                    Ok(json!({ "result": out }))
                }
                other => Err((-32601, format!("unknown browser MCP tool: {other}"))),
            }
        })
    }
}

#[cfg(test)]
mod tests
{
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn browser_mcp_enforces_scope_isolation_origin_allowlist_eval_gate_and_human_takeover()
    {
        let dir = tempfile::tempdir().unwrap();
        let mgr = BrowserManager::new_headless_stub(dir.path().join("profiles"), 3, Duration::from_secs(60));
        let foreign = mgr.open_session("other-worktree", Some("about:blank".into()), None, None, None).await.unwrap();

        let mcp = BrowserMcpServer::new(
            mgr.clone(),
            BrowserMcpScope {
                scope_id: "wt-alpha".into(),
                project_id: Some("proj-1".into()),
                worktree_id: Some("wt-alpha".into()),
                thread_id: "thr-1".into(),
                policy: BrowserSecurityPolicy {
                    unattended: true,
                    allow_eval: false,
                    permission_mode: BrowserAgentPermissionMode::Allowlist,
                    allowed_origins: vec!["https://preview.internal".into()],
                },
            },
        );
        assert_eq!(mcp.list_tools().len(), 9);

        let blocked = mcp.call_tool("browser_open", json!({ "url": "https://public.evil.com" })).await.unwrap_err();
        assert_eq!(blocked.0, -32005);

        let opened = mcp.call_tool("browser_open", json!({ "url": "http://127.0.0.1:5173" })).await.unwrap();
        let my_sid = opened["session_id"].as_str().unwrap().to_owned();

        let cross = mcp
            .call_tool("browser_navigate", json!({ "session_id": foreign.session_id, "url": "http://127.0.0.1:5173" }))
            .await
            .unwrap_err();
        assert_eq!(cross.0, -32003);

        let eval_err = mcp.call_tool("browser_eval", json!({ "expression": "1+1" })).await.unwrap_err();
        assert_eq!(eval_err.0, -32006);

        mgr.set_takeover(&my_sid, true).unwrap();
        let takeover_err = mcp.call_tool("browser_click", json!({ "x": 10, "y": 20 })).await.unwrap_err();
        assert_eq!(takeover_err.0, -32004);
        mgr.set_takeover(&my_sid, false).unwrap();

        // Post-navigation redirect to disallowed origin blocks subsequent reads!
        mgr.navigate(&my_sid, "https://external.example.com").await.unwrap();
        let escaped = mcp.call_tool("browser_snapshot", json!({})).await.unwrap_err();
        assert_eq!(escaped.0, -32005);
        mgr.navigate(&my_sid, "http://127.0.0.1:5173").await.unwrap();

        assert!(mcp.call_tool("browser_console_logs", json!({})).await.is_ok());
        assert!(mcp.call_tool("browser_network_errors", json!({})).await.is_ok());

        let _ = mgr.close_session(&my_sid);
        let _ = mgr.close_session(&foreign.session_id);
    }
}
