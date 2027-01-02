//! Specialized registry JSON parsers for Official MCP Registry v0, Antigravity Community
//! Plugin Registry v2 (`index-v2.json`), and npm Pi Agent Packages (`keywords:pi-package`, `#36`, `#46`).

use std::collections::HashSet;

use akmux_protocol::*;
use serde_json::Value;

use super::remote::humanize_slug;

/// Parses Official MCP Registry v0/v0.1 (`{"servers":[{"server":{...},"_meta":{...}}]}`).
pub(super) fn parse_official_mcp_registry_json(src: &MarketplaceSourceDto, entries: &[Value]) -> Vec<MarketplaceCatalogItemDto>
{
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for wrapper in entries.iter().take(80) {
        let meta = wrapper.pointer("/_meta/io.modelcontextprotocol.registry~1official");
        if let Some(m) = meta {
            if m.get("isLatest").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            if let Some(status) = m.get("status").and_then(Value::as_str) {
                if !status.eq_ignore_ascii_case("active") {
                    continue;
                }
            }
        }
        let Some(srv) = wrapper.get("server") else { continue };
        let Some(raw_name) = srv.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let short_id = raw_name.rsplit('/').next().unwrap_or(raw_name).trim();
        let mut canonical_id = format!("mcp-{short_id}");
        if !seen.insert(canonical_id.to_ascii_lowercase()) {
            // Avoid colliding distinct namespaces that share a short server name (e.g. `io.a/server` vs `io.b/server`, `L6`).
            let qualified: String = raw_name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
            canonical_id = format!("mcp-{}", qualified.trim_matches('-'));
            if !seen.insert(canonical_id.to_ascii_lowercase()) {
                continue;
            }
        }
        let title = srv
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| humanize_slug(short_id));
        let desc = srv.get("description").and_then(Value::as_str).unwrap_or("").trim().to_owned();
        let version = srv.get("version").and_then(Value::as_str).unwrap_or("latest").to_owned();
        let author = raw_name.split('/').next().unwrap_or("MCP Registry").to_owned();
        let install_url = srv
            .get("websiteUrl")
            .or_else(|| srv.pointer("/repository/url"))
            .and_then(Value::as_str)
            .filter(|u| u.trim().starts_with("https://"))
            .unwrap_or(&src.url)
            .to_owned();

        let (mut mcp_command, mut mcp_args, mut mcp_url) = (None, Vec::new(), None);
        if let Some(pkgs) = srv.get("packages").and_then(Value::as_array) {
            for pkg in pkgs {
                let reg = pkg.get("registryType").or_else(|| pkg.get("registry_type")).and_then(Value::as_str).unwrap_or("");
                let ident = pkg.get("identifier").and_then(Value::as_str).unwrap_or("").trim();
                if ident.is_empty() {
                    continue;
                }
                match reg.to_ascii_lowercase().as_str() {
                    "npm" => {
                        mcp_command = Some("npx".into());
                        mcp_args = vec!["-y".into(), ident.to_owned()];
                        break;
                    }
                    "pypi" => {
                        mcp_command = Some("uvx".into());
                        mcp_args = vec![ident.to_owned()];
                        break;
                    }
                    _ => {}
                }
            }
        }
        if mcp_command.is_none() {
            if let Some(remotes) = srv.get("remotes").and_then(Value::as_array) {
                mcp_url = remotes.iter().filter_map(|r| r.get("url").and_then(Value::as_str)).next().map(ToOwned::to_owned);
            }
        }
        if mcp_command.is_none() && mcp_url.is_none() {
            continue;
        }
        out.push(MarketplaceCatalogItemDto {
            id: canonical_id,
            kind: MarketplaceKind::Mcp,
            source_id: src.id.clone(),
            source_name: src.name.clone(),
            name: title,
            description: desc,
            version,
            author,
            install_url,
            mcp_command,
            mcp_args,
            mcp_url,
            installed: false,
            installed_agents: Vec::new(),
            installed_global: false,
        });
    }
    out
}

/// Parses Antigravity Community Plugin Registry v2 (`index-v2.json`), ranking by registry quality score (`#46`).
pub(super) fn parse_antigravity_registry_json(src: &MarketplaceSourceDto, entries: &[Value]) -> Vec<MarketplaceCatalogItemDto>
{
    let mut ranked: Vec<(f64, &Value)> = entries
        .iter()
        .map(|entry| {
            let score = entry
                .get("score")
                .and_then(Value::as_f64)
                .unwrap_or_else(|| entry.pointer("/stats/stars").and_then(Value::as_f64).unwrap_or(0.0));
            (score, entry)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (_, entry) in ranked.into_iter().take(60) {
        let raw_id = entry.get("id").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let plugin_name = entry.get("pluginName").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| plugin_name.map(humanize_slug))
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let slug = plugin_name.unwrap_or_else(|| raw_id.rsplit('/').next().unwrap_or(&name));
        let canonical_id = format!("agy-{slug}");
        if !seen.insert(canonical_id.to_ascii_lowercase()) {
            continue;
        }
        let desc = entry
            .get("summary")
            .or_else(|| entry.get("description"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let version = entry.get("version").and_then(Value::as_str).unwrap_or("1.0.0").to_owned();
        let author = entry
            .pointer("/author/login")
            .or_else(|| entry.pointer("/author/name"))
            .and_then(Value::as_str)
            .unwrap_or("Antigravity Community")
            .to_owned();
        let install_url = entry
            .get("repoUrl")
            .and_then(Value::as_str)
            .filter(|u| u.trim().starts_with("https://"))
            .map(ToOwned::to_owned)
            .or_else(|| raw_id.contains('/').then(|| format!("https://github.com/{raw_id}")))
            .unwrap_or_else(|| src.url.clone());

        out.push(MarketplaceCatalogItemDto {
            id: canonical_id,
            kind: MarketplaceKind::Plugin,
            source_id: src.id.clone(),
            source_name: src.name.clone(),
            name,
            description: desc,
            version,
            author,
            install_url,
            mcp_command: None,
            mcp_args: Vec::new(),
            mcp_url: None,
            installed: false,
            installed_agents: Vec::new(),
            installed_global: false,
        });
    }
    out
}

/// Parses npm search API responses (`registry.npmjs.org/-/v1/search?text=keywords:pi-package`, `#46`).
pub(super) fn parse_npm_pi_packages_json(src: &MarketplaceSourceDto, objects: &[Value]) -> Vec<MarketplaceCatalogItemDto>
{
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for obj in objects.iter().take(48) {
        let Some(pkg) = obj.get("package") else { continue };
        let Some(name) = pkg.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let canonical_id = format!("pi-pkg-{}", name.trim_start_matches('@').replace('/', "-"));
        if !seen.insert(canonical_id.to_ascii_lowercase()) {
            continue;
        }
        let desc = pkg.get("description").and_then(Value::as_str).unwrap_or("").trim().to_owned();
        let version = pkg.get("version").and_then(Value::as_str).unwrap_or("latest").to_owned();
        let author = pkg.pointer("/publisher/username").and_then(Value::as_str).unwrap_or("Pi Community").to_owned();
        let raw_repo = pkg
            .pointer("/links/repository")
            .or_else(|| pkg.pointer("/links/homepage"))
            .or_else(|| pkg.pointer("/links/npm"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let install_url = clean_git_repo_url(raw_repo).unwrap_or_else(|| format!("https://www.npmjs.com/package/{name}"));

        out.push(MarketplaceCatalogItemDto {
            id: canonical_id,
            kind: MarketplaceKind::Plugin,
            source_id: src.id.clone(),
            source_name: src.name.clone(),
            name: name.to_owned(),
            description: desc,
            version,
            author,
            install_url,
            mcp_command: None,
            mcp_args: Vec::new(),
            mcp_url: None,
            installed: false,
            installed_agents: Vec::new(),
            installed_global: false,
        });
    }
    out
}

fn clean_git_repo_url(raw: &str) -> Option<String>
{
    let trimmed = raw.trim().strip_prefix("git+").unwrap_or(raw.trim()).trim_end_matches(".git");
    if trimmed.starts_with("https://") {
        Some(trimmed.to_owned())
    } else {
        None
    }
}
