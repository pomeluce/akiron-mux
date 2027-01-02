//! Plugin, MCP, and Skill Marketplace Registry + Installed Plugin Manager (`#3`, `#7`, `#8`, `#10`).
//!
//! Cohesive split:
//! - `mod.rs`: SQLite-persisted marketplace source CRUD, skill slug normalization, catalog installation state matching, and tests
//! - `catalog.rs`: curated fallback official catalogs (`Plugin` / `Mcp` / `Skill`)
//! - `remote.rs`: live remote GitHub / Official MCP Registry / JSON manifest fetchers with TTL cache.

mod catalog;
mod parsers;
mod remote;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use akmux_protocol::*;

use self::catalog::builtin_catalog_for;
use self::remote::{default_http_get, fetch_remote_marketplace_items_cached_with, HttpGetFn};
use crate::storage::DaemonStorage;

const KEY_MARKETPLACES: &str = "marketplace_sources_v1";
const KEY_INSTALLED_PLUGINS: &str = "installed_plugins_v1";

pub fn default_builtin_marketplaces() -> Vec<MarketplaceSourceDto>
{
    vec![
        MarketplaceSourceDto {
            id: "builtin-plugins-official".into(),
            kind: MarketplaceKind::Plugin,
            name: "OpenAI Codex Plugins".into(),
            url: "https://github.com/openai/plugins".into(),
            builtin: true,
            enabled: true,
        },
        MarketplaceSourceDto {
            id: "builtin-plugins-antigravity".into(),
            kind: MarketplaceKind::Plugin,
            name: "Antigravity Plugins".into(),
            url: "https://domush.github.io/antigravity-plugin-registry/index-v2.json".into(),
            builtin: true,
            enabled: true,
        },
        MarketplaceSourceDto {
            id: "builtin-plugins-pi".into(),
            kind: MarketplaceKind::Plugin,
            name: "Pi Agent Packages".into(),
            url: "https://registry.npmjs.org/-/v1/search?text=keywords:pi-package&size=40".into(),
            builtin: true,
            enabled: true,
        },
        MarketplaceSourceDto {
            id: "builtin-mcp-official".into(),
            kind: MarketplaceKind::Mcp,
            name: "MCP Official Registry".into(),
            url: "https://registry.modelcontextprotocol.io/v0/servers?limit=40".into(),
            builtin: true,
            enabled: true,
        },
        MarketplaceSourceDto {
            id: "builtin-skills-antigravity".into(),
            kind: MarketplaceKind::Skill,
            name: "Antigravity Skills".into(),
            url: "https://github.com/rmyndharis/antigravity-skills".into(),
            builtin: true,
            enabled: true,
        },
        MarketplaceSourceDto {
            id: "builtin-skills-pi".into(),
            kind: MarketplaceKind::Skill,
            name: "Pi Agent Skills".into(),
            url: "https://github.com/badlogic/pi-skills".into(),
            builtin: true,
            enabled: true,
        },
    ]
}

pub fn list_marketplaces(storage: &DaemonStorage) -> Vec<MarketplaceSourceDto>
{
    let saved: Vec<MarketplaceSourceDto> = storage
        .get_setting_json(KEY_MARKETPLACES)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut out = default_builtin_marketplaces();
    for src in saved {
        if let Some(existing) = out.iter_mut().find(|b| b.id == src.id) {
            existing.enabled = src.enabled;
        } else if !src.builtin {
            out.push(src);
        }
    }
    out
}

fn save_marketplaces(storage: &DaemonStorage, list: &[MarketplaceSourceDto]) -> Result<(), RpcError>
{
    let raw = serde_json::to_string(list).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    storage
        .set_setting_json(KEY_MARKETPLACES, &raw)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))
}

pub fn add_marketplace(storage: &DaemonStorage, kind: MarketplaceKind, name: &str, url: &str) -> Result<Vec<MarketplaceSourceDto>, RpcError>
{
    let clean_url = normalize_marketplace_url(url)?;
    let display_name = if name.trim().is_empty() {
        clean_url.trim_end_matches('/').rsplit('/').next().unwrap_or("Marketplace").to_owned()
    } else {
        name.trim().to_owned()
    };
    let mut list = list_marketplaces(storage);
    if list.iter().any(|m| m.kind == kind && m.url.eq_ignore_ascii_case(&clean_url)) {
        return Err(RpcError::new(RpcErrorCode::Conflict, "marketplace URL already exists"));
    }
    list.push(MarketplaceSourceDto {
        id: format!("mkt-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
        kind,
        name: display_name,
        url: clean_url,
        builtin: false,
        enabled: true,
    });
    save_marketplaces(storage, &list)?;
    Ok(list)
}

pub fn remove_marketplace(storage: &DaemonStorage, id: &str) -> Result<Vec<MarketplaceSourceDto>, RpcError>
{
    let mut list = list_marketplaces(storage);
    if list.iter().any(|m| m.id == id && m.builtin) {
        if let Some(m) = list.iter_mut().find(|m| m.id == id) {
            m.enabled = false;
        }
    } else {
        list.retain(|m| m.id != id);
    }
    save_marketplaces(storage, &list)?;
    Ok(list)
}

pub fn toggle_marketplace(storage: &DaemonStorage, id: &str, enabled: bool) -> Result<Vec<MarketplaceSourceDto>, RpcError>
{
    let mut list = list_marketplaces(storage);
    if let Some(m) = list.iter_mut().find(|m| m.id == id) {
        m.enabled = enabled;
    }
    save_marketplaces(storage, &list)?;
    Ok(list)
}

pub fn list_installed_plugins(storage: &DaemonStorage) -> Vec<InstalledPluginDto>
{
    storage
        .get_setting_json(KEY_INSTALLED_PLUGINS)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_installed_plugins(storage: &DaemonStorage, list: &[InstalledPluginDto]) -> Result<(), RpcError>
{
    let raw = serde_json::to_string(list).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    storage
        .set_setting_json(KEY_INSTALLED_PLUGINS, &raw)
        .map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))
}

pub fn normalize_marketplace_url(raw: &str) -> Result<String, RpcError>
{
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(RpcError::new(RpcErrorCode::InvalidRequest, "invalid URL"));
    }
    if !trimmed.contains("://") && trimmed.matches('/').count() == 1 {
        let mut parts = trimmed.split('/');
        let owner = parts.next().unwrap_or("");
        let repo = parts.next().unwrap_or("");
        let ok = |s: &str| !s.is_empty() && s != "." && s != ".." && !s.contains("..") && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if ok(owner) && ok(repo) {
            return Ok(format!("https://github.com/{owner}/{repo}"));
        }
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, "invalid URL"))?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err(RpcError::new(RpcErrorCode::Unauthorized, "remote downloads require HTTPS"));
    }
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

/// Converts any display name or ID into a strictly valid skill slug (`[a-z0-9-]`, single hyphens only, `1..=64` chars).
pub fn slugify_skill_identifier(raw: &str) -> String
{
    let mut out = String::with_capacity(raw.len().min(64));
    let mut prev_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 64 {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

/// Derives the canonical skill directory/name slug for a marketplace skill item (`#10`).
/// Prefers the item's explicit slug-like `id` (stripped of custom `mkt-...-` prefix if present)
/// and falls back cleanly to slugified `name`.
pub fn marketplace_skill_slug(item: &MarketplaceCatalogItemDto) -> String
{
    let raw_id = item.id.strip_prefix(&format!("{}-", item.source_id)).unwrap_or(item.id.as_str());
    let from_id = slugify_skill_identifier(raw_id);
    if !from_id.is_empty() {
        return from_id;
    }
    let from_name = slugify_skill_identifier(&item.name);
    if !from_name.is_empty() {
        return from_name;
    }
    "marketplace-skill".into()
}

/// Canonical MCP server name derived from a marketplace MCP item.
pub fn marketplace_mcp_server_name(item: &MarketplaceCatalogItemDto) -> String
{
    let slug: String = item.id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '-' | '_' | '.')).take(64).collect();
    if slug.is_empty() {
        let from_name = slugify_skill_identifier(&item.name);
        if from_name.is_empty() {
            "mcp-server".into()
        } else {
            from_name
        }
    } else {
        slug
    }
}

/// Fetches catalog items from all enabled marketplaces of `kind`, computing accurate per-Agent
/// and global installation coverage so users can install to additional Agents at any time (`#2`, `#3`, `#10`).
pub fn fetch_marketplace_catalog(
    storage: &DaemonStorage,
    kind: MarketplaceKind,
    installed_skills: &[SkillEntryDto],
    installed_mcps: &[McpServerDto],
    enabled_agents: &[AgentKind],
) -> Vec<MarketplaceCatalogItemDto>
{
    if cfg!(test) {
        return fetch_marketplace_catalog_with_fetcher(
            storage,
            kind,
            installed_skills,
            installed_mcps,
            enabled_agents,
            &|_, _| Err(RpcError::new(RpcErrorCode::Internal, "offline in unit tests")),
            false,
        );
    }
    fetch_marketplace_catalog_with_fetcher(storage, kind, installed_skills, installed_mcps, enabled_agents, &default_http_get, true)
}

pub(super) fn fetch_marketplace_catalog_with_fetcher(
    storage: &DaemonStorage,
    kind: MarketplaceKind,
    installed_skills: &[SkillEntryDto],
    installed_mcps: &[McpServerDto],
    enabled_agents: &[AgentKind],
    http_get: HttpGetFn<'_>,
    use_cache: bool,
) -> Vec<MarketplaceCatalogItemDto>
{
    let sources: Vec<MarketplaceSourceDto> = list_marketplaces(storage).into_iter().filter(|s| s.kind == kind && s.enabled).collect();
    let installed_plugins = list_installed_plugins(storage);

    // Fetch enabled marketplace sources concurrently so multiple registries don't block sequentially (`A4`).
    let fetched_per_source: Vec<(MarketplaceSourceDto, Vec<MarketplaceCatalogItemDto>)> = std::thread::scope(|s| {
        let handles: Vec<_> = sources
            .into_iter()
            .map(|src| {
                s.spawn(move || {
                    let live = fetch_remote_marketplace_items_cached_with(&src, http_get, use_cache).unwrap_or_default();
                    (src, live)
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });

    let mut items = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut push_unique = |item: MarketplaceCatalogItemDto| {
        let dedup_key = match kind {
            MarketplaceKind::Skill => marketplace_skill_slug(&item),
            MarketplaceKind::Mcp => marketplace_mcp_server_name(&item).to_ascii_lowercase(),
            MarketplaceKind::Plugin => format!("{}:{}", item.source_id.to_ascii_lowercase(), item.id.to_ascii_lowercase()),
        };
        if seen_keys.insert(dedup_key) {
            items.push(item);
        }
    };

    for (src, live) in fetched_per_source {
        if src.builtin {
            if kind == MarketplaceKind::Mcp {
                // Keep core official MCP servers pinned first, then append live registry discoveries
                for item in builtin_catalog_for(&src) {
                    push_unique(item);
                }
                for item in live {
                    push_unique(item);
                }
            } else if !live.is_empty() {
                for item in live {
                    push_unique(item);
                }
            } else {
                for item in builtin_catalog_for(&src) {
                    push_unique(item);
                }
            }
        } else {
            for item in live {
                push_unique(item);
            }
        }
    }

    for item in &mut items {
        let mut agents: Vec<AgentKind> = Vec::new();
        let mut is_global = false;
        match kind {
            MarketplaceKind::Plugin => {
                for p in installed_plugins.iter().filter(|p| p.id == item.id) {
                    for &ag in &p.agents {
                        if !agents.contains(&ag) {
                            agents.push(ag);
                        }
                    }
                }
                is_global = !enabled_agents.is_empty() && enabled_agents.iter().all(|a| agents.contains(a));
            }
            MarketplaceKind::Mcp => {
                let srv = marketplace_mcp_server_name(item);
                for s in installed_mcps
                    .iter()
                    .filter(|s| s.name.eq_ignore_ascii_case(&srv) || s.name.eq_ignore_ascii_case(&item.id) || s.name.eq_ignore_ascii_case(&item.name))
                {
                    if !agents.contains(&s.agent) {
                        agents.push(s.agent);
                    }
                }
                is_global = !enabled_agents.is_empty() && enabled_agents.iter().all(|a| agents.contains(a));
            }
            MarketplaceKind::Skill => {
                let canonical = marketplace_skill_slug(item);
                let name_slug = slugify_skill_identifier(&item.name);
                for sk in installed_skills {
                    let n_slug = slugify_skill_identifier(&sk.name);
                    let matched = sk.name.eq_ignore_ascii_case(&item.name)
                        || sk.name.eq_ignore_ascii_case(&item.id)
                        || sk.name.eq_ignore_ascii_case(&canonical)
                        || (!name_slug.is_empty() && n_slug == name_slug)
                        || n_slug == canonical;
                    if !matched {
                        continue;
                    }
                    if sk.scope == SkillScope::SharedGlobal {
                        is_global = true;
                    }
                    if let Some(owner) = sk.owner_agent {
                        if !agents.contains(&owner) {
                            agents.push(owner);
                        }
                    }
                    for &ag in &sk.enabled_for_agents {
                        if !agents.contains(&ag) {
                            agents.push(ag);
                        }
                    }
                }
            }
        }
        item.installed_agents = agents;
        item.installed_global = is_global;
        item.installed = is_global || !item.installed_agents.is_empty();
    }
    items
}
