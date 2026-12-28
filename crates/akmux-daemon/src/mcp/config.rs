//! Multi-Agent MCP Server Config Manager (`9e`: Settings → Plugins → MCP).
//!
//! Reads and updates native MCP server entries strictly for enabled Agents while preserving
//! all unrelated keys and NEVER exposing environment secret values over RPC:
//! - Codex: `~/.codex/config.toml` `[mcp_servers.<name>]` via `toml_edit`
//! - Antigravity: `~/.gemini/antigravity-cli/settings.json` `mcpServers`
//! - Pi: `~/.pi/agent/mcp.json` `mcpServers`

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use akmux_protocol::*;
use serde_json::{Map, Value};
use toml_edit::{Array, DocumentMut, Item, Table};

#[derive(Clone, Debug)]
pub struct McpConfigRoots
{
    pub codex_home: PathBuf,
    pub agy_home: PathBuf,
    pub pi_home: PathBuf,
}

impl McpConfigRoots
{
    pub fn for_home(home: &Path) -> Self
    {
        let codex_home = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex"));
        let agy_home = std::env::var_os("AGY_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".gemini").join("antigravity-cli"));
        let pi_home = std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from).unwrap_or_else(|| home.join(".pi").join("agent"));
        Self { codex_home, agy_home, pi_home }
    }
}

pub(crate) fn validate_server_name(raw: &str) -> Result<String, RpcError>
{
    let name = raw.trim();
    if name.is_empty() || name.len() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) || name == "." || name == ".." {
        return Err(RpcError::new(
            RpcErrorCode::InvalidRequest,
            "MCP server name must be 1–64 ASCII letters, digits, '-', '_', or '.'",
        ));
    }
    Ok(name.to_owned())
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), RpcError>
{
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(RpcError::new(
                RpcErrorCode::Unauthorized,
                format!("refusing to overwrite symlink MCP config {}", path.display()),
            ));
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("mkdir failed: {e}")))?;
    }
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("mcp");
    let tmp = path.with_file_name(format!(".{fname}.akmux-{}.tmp", uuid::Uuid::new_v4()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, format!("create private temp failed: {e}")))?;
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(RpcError::new(RpcErrorCode::Internal, format!("write temp failed: {err}")));
    }
    drop(file);
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(RpcError::new(RpcErrorCode::Internal, format!("atomic rename failed: {err}")));
    }
    Ok(())
}

fn read_existing_or_empty(path: &Path) -> Result<String, RpcError>
{
    match fs::read_to_string(path) {
        Ok(raw) => Ok(raw),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(RpcError::new(RpcErrorCode::Internal, format!("cannot read {}: {err}", path.display()))),
    }
}

pub fn list_mcp_servers(roots: &McpConfigRoots, enabled_agents: &[AgentKind]) -> Vec<McpServerDto>
{
    let mut out = Vec::new();
    for &agent in enabled_agents {
        match agent {
            AgentKind::Codex => out.extend(read_codex_mcp(&roots.codex_home.join("config.toml"))),
            AgentKind::Antigravity => out.extend(read_json_mcp(AgentKind::Antigravity, &roots.agy_home.join("settings.json"))),
            AgentKind::Pi => out.extend(read_json_mcp(AgentKind::Pi, &roots.pi_home.join("mcp.json"))),
        }
    }
    out.sort_by(|a, b| a.agent.key().cmp(b.agent.key()).then_with(|| a.name.cmp(&b.name)));
    out
}

pub(crate) fn validate_mcp_transport(transport: McpTransportKind, command: Option<&str>, args: &[String], url: Option<&str>) -> Result<(), RpcError>
{
    match transport {
        McpTransportKind::Stdio => {
            let cmd = command.map(str::trim).unwrap_or("");
            if cmd.is_empty() || cmd.chars().any(char::is_control) {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "Stdio MCP server requires a non-empty command with no control characters",
                ));
            }
            if args.iter().any(|a| a.chars().any(char::is_control)) {
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "MCP server arguments must not contain control characters"));
            }
        }
        McpTransportKind::Http => {
            let u = url.map(str::trim).unwrap_or("");
            if u.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(RpcError::new(
                    RpcErrorCode::InvalidRequest,
                    "HTTP MCP URL must not contain whitespace or control characters",
                ));
            }
            let parsed = url::Url::parse(u).map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, "HTTP MCP server requires a valid http(s):// URL"))?;
            if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
                return Err(RpcError::new(RpcErrorCode::InvalidRequest, "HTTP MCP server requires a valid http(s):// URL with a host"));
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn save_mcp_server(
    roots: &McpConfigRoots,
    agent: AgentKind,
    name: &str,
    transport: McpTransportKind,
    command: Option<&str>,
    args: &[String],
    url: Option<&str>,
    enabled: bool,
) -> Result<(), RpcError>
{
    let clean_name = validate_server_name(name)?;
    validate_mcp_transport(transport, command, args, url)?;
    match agent {
        AgentKind::Codex => save_codex_mcp(&roots.codex_home.join("config.toml"), &clean_name, transport, command, args, url, enabled),
        AgentKind::Antigravity => save_json_mcp(&roots.agy_home.join("settings.json"), &clean_name, transport, command, args, url, enabled),
        AgentKind::Pi => save_json_mcp(&roots.pi_home.join("mcp.json"), &clean_name, transport, command, args, url, enabled),
    }
}

pub fn toggle_mcp_server(roots: &McpConfigRoots, agent: AgentKind, name: &str, enabled: bool) -> Result<(), RpcError>
{
    let clean_name = validate_server_name(name)?;
    match agent {
        AgentKind::Codex => toggle_codex_mcp(&roots.codex_home.join("config.toml"), &clean_name, enabled),
        AgentKind::Antigravity => toggle_json_mcp(&roots.agy_home.join("settings.json"), &clean_name, enabled),
        AgentKind::Pi => toggle_json_mcp(&roots.pi_home.join("mcp.json"), &clean_name, enabled),
    }
}

pub fn delete_mcp_server(roots: &McpConfigRoots, agent: AgentKind, name: &str) -> Result<(), RpcError>
{
    let clean_name = validate_server_name(name)?;
    match agent {
        AgentKind::Codex => delete_codex_mcp(&roots.codex_home.join("config.toml"), &clean_name),
        AgentKind::Antigravity => delete_json_mcp(&roots.agy_home.join("settings.json"), &clean_name),
        AgentKind::Pi => delete_json_mcp(&roots.pi_home.join("mcp.json"), &clean_name),
    }
}

pub(crate) fn read_codex_mcp(path: &Path) -> Vec<McpServerDto>
{
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(doc) = raw.parse::<DocumentMut>() else {
        return Vec::new();
    };
    let Some(tbl) = doc.get("mcp_servers").and_then(Item::as_table) else {
        return Vec::new();
    };
    let src = path.to_string_lossy().into_owned();
    let mut out = Vec::new();
    for (name, item) in tbl.iter() {
        let Some(st) = item.as_table() else { continue };
        let url = st.get("url").and_then(Item::as_str).map(ToOwned::to_owned);
        let command = st.get("command").and_then(Item::as_str).map(ToOwned::to_owned);
        let args: Vec<String> = st
            .get("args")
            .and_then(Item::as_array)
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(ToOwned::to_owned)).collect())
            .unwrap_or_default();
        let env_keys: Vec<String> = st
            .get("env")
            .and_then(Item::as_table)
            .map(|e| e.iter().map(|(k, _)| k.to_owned()).collect())
            .unwrap_or_default();
        let enabled = st.get("enabled").and_then(Item::as_bool).unwrap_or(true);
        let transport = if url.is_some() { McpTransportKind::Http } else { McpTransportKind::Stdio };
        out.push(McpServerDto {
            agent: AgentKind::Codex,
            name: name.to_owned(),
            transport,
            command,
            args,
            url,
            env_keys,
            enabled,
            source_path: src.clone(),
        });
    }
    out
}

pub(crate) fn save_codex_mcp(path: &Path, name: &str, transport: McpTransportKind, command: Option<&str>, args: &[String], url: Option<&str>, enabled: bool)
    -> Result<(), RpcError>
{
    let raw = read_existing_or_empty(path)?;
    let mut doc = if raw.trim().is_empty() {
        DocumentMut::new()
    } else {
        raw.parse::<DocumentMut>()
            .map_err(|e| RpcError::new(RpcErrorCode::Conflict, format!("invalid Codex config.toml: {e}")))?
    };
    if !doc.contains_key("mcp_servers") {
        doc["mcp_servers"] = Item::Table(Table::new());
    }
    let servers = doc["mcp_servers"]
        .as_table_mut()
        .ok_or_else(|| RpcError::new(RpcErrorCode::Conflict, "mcp_servers in config.toml is not a table"))?;
    let mut entry = servers.get(name).and_then(Item::as_table).cloned().unwrap_or_default();
    match transport {
        McpTransportKind::Stdio => {
            entry.remove("url");
            entry["command"] = toml_edit::value(command.unwrap_or("").trim());
            let mut arr = Array::new();
            for a in args {
                arr.push(a.as_str());
            }
            entry["args"] = toml_edit::value(arr);
        }
        McpTransportKind::Http => {
            entry.remove("command");
            entry.remove("args");
            entry["url"] = toml_edit::value(url.unwrap_or("").trim());
        }
    }
    entry["enabled"] = toml_edit::value(enabled);
    servers.insert(name, Item::Table(entry));
    write_atomic_bytes(path, doc.to_string().as_bytes())
}

pub(crate) fn toggle_codex_mcp(path: &Path, name: &str, enabled: bool) -> Result<(), RpcError>
{
    let raw = fs::read_to_string(path).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("cannot read {}: {e}", path.display())))?;
    let mut doc = raw
        .parse::<DocumentMut>()
        .map_err(|e| RpcError::new(RpcErrorCode::Conflict, format!("invalid Codex config.toml: {e}")))?;
    let entry = doc
        .get_mut("mcp_servers")
        .and_then(Item::as_table_mut)
        .and_then(|t| t.get_mut(name))
        .and_then(Item::as_table_mut)
        .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("MCP server `{name}` not found")))?;
    entry["enabled"] = toml_edit::value(enabled);
    write_atomic_bytes(path, doc.to_string().as_bytes())
}

pub(crate) fn delete_codex_mcp(path: &Path, name: &str) -> Result<(), RpcError>
{
    let raw = fs::read_to_string(path).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("cannot read {}: {e}", path.display())))?;
    let mut doc = raw
        .parse::<DocumentMut>()
        .map_err(|e| RpcError::new(RpcErrorCode::Conflict, format!("invalid Codex config.toml: {e}")))?;
    if let Some(tbl) = doc.get_mut("mcp_servers").and_then(Item::as_table_mut) {
        tbl.remove(name);
    }
    write_atomic_bytes(path, doc.to_string().as_bytes())
}

pub(crate) fn read_json_mcp(agent: AgentKind, path: &Path) -> Vec<McpServerDto>
{
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(map) = val.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    let src = path.to_string_lossy().into_owned();
    let mut out = Vec::new();
    for (name, item) in map {
        let Some(obj) = item.as_object() else { continue };
        let url = obj
            .get("url")
            .or_else(|| obj.get("serverUrl"))
            .or_else(|| obj.get("httpUrl"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let command = obj.get("command").and_then(Value::as_str).map(ToOwned::to_owned);
        let args: Vec<String> = obj
            .get("args")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(ToOwned::to_owned)).collect())
            .unwrap_or_default();
        let env_keys: Vec<String> = obj.get("env").and_then(Value::as_object).map(|e| e.keys().cloned().collect()).unwrap_or_default();
        let disabled = obj.get("disabled").and_then(Value::as_bool).unwrap_or(false);
        let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(!disabled);
        let transport = if url.is_some() { McpTransportKind::Http } else { McpTransportKind::Stdio };
        out.push(McpServerDto {
            agent,
            name: name.clone(),
            transport,
            command,
            args,
            url,
            env_keys,
            enabled,
            source_path: src.clone(),
        });
    }
    out
}

pub(crate) fn save_json_mcp(path: &Path, name: &str, transport: McpTransportKind, command: Option<&str>, args: &[String], url: Option<&str>, enabled: bool)
    -> Result<(), RpcError>
{
    let raw = read_existing_or_empty(path)?;
    let mut root: Map<String, Value> = if raw.trim().is_empty() {
        Map::new()
    } else {
        serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .ok_or_else(|| RpcError::new(RpcErrorCode::Conflict, format!("invalid JSON in {}", path.display())))?
    };
    let servers = root
        .entry("mcpServers".to_owned())
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| RpcError::new(RpcErrorCode::Conflict, "mcpServers is not a JSON object"))?;
    let mut entry = servers.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
    match transport {
        McpTransportKind::Stdio => {
            entry.remove("url");
            entry.remove("serverUrl");
            entry.remove("httpUrl");
            entry.insert("command".into(), Value::String(command.unwrap_or("").trim().to_owned()));
            entry.insert("args".into(), Value::Array(args.iter().cloned().map(Value::String).collect()));
        }
        McpTransportKind::Http => {
            entry.remove("command");
            entry.remove("args");
            entry.remove("serverUrl");
            entry.remove("httpUrl");
            entry.insert("url".into(), Value::String(url.unwrap_or("").trim().to_owned()));
        }
    }
    entry.remove("enabled");
    entry.insert("disabled".into(), Value::Bool(!enabled));
    servers.insert(name.to_owned(), Value::Object(entry));
    let mut bytes = serde_json::to_vec_pretty(&Value::Object(root)).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    bytes.push(b'\n');
    write_atomic_bytes(path, &bytes)
}

pub(crate) fn toggle_json_mcp(path: &Path, name: &str, enabled: bool) -> Result<(), RpcError>
{
    let raw = fs::read_to_string(path).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("cannot read {}: {e}", path.display())))?;
    let mut root = serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .ok_or_else(|| RpcError::new(RpcErrorCode::Conflict, format!("invalid JSON in {}", path.display())))?;
    let entry = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|m| m.get_mut(name))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| RpcError::new(RpcErrorCode::NotFound, format!("MCP server `{name}` not found")))?;
    entry.insert("disabled".into(), Value::Bool(!enabled));
    entry.remove("enabled");
    let mut bytes = serde_json::to_vec_pretty(&Value::Object(root)).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    bytes.push(b'\n');
    write_atomic_bytes(path, &bytes)
}

pub(crate) fn delete_json_mcp(path: &Path, name: &str) -> Result<(), RpcError>
{
    let raw = fs::read_to_string(path).map_err(|e| RpcError::new(RpcErrorCode::NotFound, format!("cannot read {}: {e}", path.display())))?;
    let mut root = serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .ok_or_else(|| RpcError::new(RpcErrorCode::Conflict, format!("invalid JSON in {}", path.display())))?;
    if let Some(m) = root.get_mut("mcpServers").and_then(Value::as_object_mut) {
        m.remove(name);
    }
    let mut bytes = serde_json::to_vec_pretty(&Value::Object(root)).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    bytes.push(b'\n');
    write_atomic_bytes(path, &bytes)
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn mcp_config_roundtrips_codex_agy_pi_without_exposing_secret_env_values()
    {
        let dir = tempfile::tempdir().unwrap();
        let roots = McpConfigRoots {
            codex_home: dir.path().join("codex"),
            agy_home: dir.path().join("agy"),
            pi_home: dir.path().join("pi"),
        };
        fs::create_dir_all(&roots.codex_home).unwrap();
        fs::write(
            roots.codex_home.join("config.toml"),
            "model = \"gpt-5.4\"\n\n[mcp_servers.github]\ncommand = \"npx\"\nargs = [\"-y\", \"@modelcontextprotocol/server-github\"]\n\n[mcp_servers.github.env]\nGITHUB_TOKEN = \"ghp_super_secret_value\"\n",
        )
        .unwrap();

        save_mcp_server(
            &roots,
            AgentKind::Antigravity,
            "docs",
            McpTransportKind::Http,
            None,
            &[],
            Some("https://docs.example.com/mcp"),
            true,
        )
        .unwrap();

        let list = list_mcp_servers(&roots, &[AgentKind::Codex, AgentKind::Antigravity]);
        assert_eq!(list.len(), 2);
        let gh = list.iter().find(|s| s.name == "github").unwrap();
        assert_eq!(gh.env_keys, vec!["GITHUB_TOKEN".to_owned()]);
        // Verify secret value is NEVER serialized into DTO
        let serialized = serde_json::to_string(gh).unwrap();
        assert!(!serialized.contains("ghp_super_secret_value"));

        toggle_mcp_server(&roots, AgentKind::Codex, "github", false).unwrap();
        let updated = list_mcp_servers(&roots, &[AgentKind::Codex]);
        assert!(!updated[0].enabled);
        // Preserves unrelated config.toml keys
        let toml_after = fs::read_to_string(roots.codex_home.join("config.toml")).unwrap();
        assert!(toml_after.contains("model = \"gpt-5.4\""));

        delete_mcp_server(&roots, AgentKind::Antigravity, "docs").unwrap();
        assert!(list_mcp_servers(&roots, &[AgentKind::Antigravity]).is_empty());

        // Security regression (`P0-4`): atomic writes MUST stay 0o600 on Unix.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(roots.codex_home.join("config.toml")).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Security regression (`P1-3`): saving over an entry with `"enabled": true` & `"httpUrl"` cleans stale keys.
        fs::create_dir_all(&roots.pi_home).unwrap();
        fs::write(
            roots.pi_home.join("mcp.json"),
            r#"{"mcpServers":{"legacy":{"httpUrl":"https://old.example/mcp","enabled":true}}}"#,
        )
        .unwrap();
        save_mcp_server(&roots, AgentKind::Pi, "legacy", McpTransportKind::Stdio, Some("npx"), &["-y".into()], None, false).unwrap();
        let pi_list = list_mcp_servers(&roots, &[AgentKind::Pi]);
        assert_eq!(pi_list.len(), 1);
        assert_eq!(pi_list[0].transport, McpTransportKind::Stdio);
        assert!(!pi_list[0].enabled);
    }
}
