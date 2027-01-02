//! Remote marketplace fetchers & multi-format manifest parsers (`#36`, `#46`, `A4`, `L6`):
//! - OpenAI Codex Plugins (`.agents/plugins/marketplace.json`)
//! - Antigravity Plugins (`domush.github.io/antigravity-plugin-registry/index-v2.json`)
//! - Antigravity Skills (`rmyndharis/antigravity-skills/catalog.json`)
//! - Pi Agent Packages (`registry.npmjs.org/-/v1/search?text=keywords:pi-package`)
//! - Pi Agent Skills (`badlogic/pi-skills` root skill folders)
//! - Official MCP Registry API (`https://registry.modelcontextprotocol.io/v0/servers`)
//! - Generic GitHub `skills/` directories & JSON manifests
//!
//! Deepened with an injectable `HttpGetFn` seam, exact built-in manifest routing (zero wasted
//! 404 probes), short 8s timeouts, 60s negative caching for offline resilience, and expired-first
//! bounded cache eviction.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use akmux_protocol::*;
use serde_json::Value;

use super::catalog::pi_skill_known_description;
use super::parsers::{parse_antigravity_registry_json, parse_npm_pi_packages_json, parse_official_mcp_registry_json};

const MAX_CATALOG_JSON_BYTES: usize = 4 * 1024 * 1024;
const MARKETPLACE_HTTP_TIMEOUT_SECS: u64 = 8;
const REMOTE_CACHE_TTL: Duration = Duration::from_secs(600);
const REMOTE_NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(60);
const MAX_CACHE_ENTRIES: usize = 64;
const IGNORED_ROOT_SKILL_DIRS: &[&str] = &[
    ".github",
    ".git",
    ".vscode",
    "bin",
    "docs",
    "examples",
    "lib",
    "node_modules",
    "plugins",
    "scripts",
    "src",
    "test",
    "tests",
];

pub(super) type HttpGetFn<'a> = &'a (dyn Fn(&str, usize) -> Result<Vec<u8>, RpcError> + Sync);

type CacheKey = (String, String, MarketplaceKind);
struct CacheEntry
{
    fetched_at: Instant,
    items: Option<Vec<MarketplaceCatalogItemDto>>,
}
type RemoteCacheMap = HashMap<CacheKey, CacheEntry>;

fn remote_cache() -> &'static Mutex<RemoteCacheMap>
{
    static CACHE: OnceLock<Mutex<RemoteCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn default_http_get(url: &str, max_bytes: usize) -> Result<Vec<u8>, RpcError>
{
    crate::archive::download_https_bytes_with_timeout(url, max_bytes, MARKETPLACE_HTTP_TIMEOUT_SECS)
}

pub(super) fn fetch_remote_marketplace_items_cached_with(src: &MarketplaceSourceDto, http_get: HttpGetFn<'_>, use_cache: bool) -> Result<Vec<MarketplaceCatalogItemDto>, RpcError>
{
    let key = (src.id.clone(), src.url.clone(), src.kind);
    if use_cache {
        if let Ok(guard) = remote_cache().lock() {
            if let Some(entry) = guard.get(&key) {
                let ttl = if entry.items.is_some() { REMOTE_CACHE_TTL } else { REMOTE_NEGATIVE_CACHE_TTL };
                if entry.fetched_at.elapsed() < ttl {
                    return match &entry.items {
                        Some(cached) => Ok(cached.clone()),
                        None => Err(RpcError::new(RpcErrorCode::Internal, "marketplace recently unreachable (cached)")),
                    };
                }
            }
        }
    }

    let result = fetch_remote_marketplace_items_with(src, http_get);
    if use_cache {
        if let Ok(mut guard) = remote_cache().lock() {
            if guard.len() >= MAX_CACHE_ENTRIES && !guard.contains_key(&key) {
                evict_stale_or_oldest(&mut guard);
            }
            let cached_val = result.as_ref().ok().filter(|v| !v.is_empty()).cloned();
            guard.insert(
                key,
                CacheEntry {
                    fetched_at: Instant::now(),
                    items: cached_val,
                },
            );
        }
    }
    result
}

fn evict_stale_or_oldest(map: &mut RemoteCacheMap)
{
    map.retain(|_, v| {
        let ttl = if v.items.is_some() { REMOTE_CACHE_TTL } else { REMOTE_NEGATIVE_CACHE_TTL };
        v.fetched_at.elapsed() < ttl
    });
    if map.len() >= MAX_CACHE_ENTRIES {
        if let Some(oldest_key) = map.iter().min_by_key(|(_, v)| v.fetched_at).map(|(k, _)| k.clone()) {
            map.remove(&oldest_key);
        }
    }
}

/// Returns `(manifest_url, branch)` candidates tailored to built-in sources to avoid wasteful 404 probes (`A4`).
fn github_manifest_candidates(src: &MarketplaceSourceDto, owner: &str, repo: &str) -> Vec<(String, &'static str)>
{
    match src.id.as_str() {
        "builtin-plugins-official" => vec![(format!("https://raw.githubusercontent.com/{owner}/{repo}/main/.agents/plugins/marketplace.json"), "main")],
        "builtin-skills-antigravity" => vec![(format!("https://raw.githubusercontent.com/{owner}/{repo}/main/catalog.json"), "main")],
        // `badlogic/pi-skills` publishes skills directly as root folders without a manifest JSON.
        "builtin-skills-pi" => Vec::new(),
        _ => vec![
            (format!("https://raw.githubusercontent.com/{owner}/{repo}/main/.agents/plugins/marketplace.json"), "main"),
            (format!("https://raw.githubusercontent.com/{owner}/{repo}/main/catalog.json"), "main"),
            (format!("https://raw.githubusercontent.com/{owner}/{repo}/main/marketplace.json"), "main"),
            (format!("https://raw.githubusercontent.com/{owner}/{repo}/master/marketplace.json"), "master"),
        ],
    }
}

pub(super) fn fetch_remote_marketplace_items_with(src: &MarketplaceSourceDto, http_get: HttpGetFn<'_>) -> Result<Vec<MarketplaceCatalogItemDto>, RpcError>
{
    if let Some((owner, repo)) = parse_github_repo_slug(&src.url) {
        let mut last_err: Option<RpcError> = None;
        for (candidate, branch) in github_manifest_candidates(src, &owner, &repo) {
            match http_get(&candidate, MAX_CATALOG_JSON_BYTES) {
                Ok(bytes) => {
                    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                        let parsed = parse_marketplace_json_with_branch(src, &val, branch);
                        if !parsed.is_empty() {
                            return Ok(parsed);
                        }
                    }
                }
                Err(err) => last_err = Some(err),
            }
        }
        if src.kind == MarketplaceKind::Skill {
            let paths: &[(&str, &str)] = if src.id == "builtin-skills-pi" {
                &[("", "")]
            } else {
                &[("skills", "skills/"), ("", "")]
            };
            for &(subpath, tree_prefix) in paths {
                let api = if subpath.is_empty() {
                    format!("https://api.github.com/repos/{owner}/{repo}/contents")
                } else {
                    format!("https://api.github.com/repos/{owner}/{repo}/contents/{subpath}")
                };
                match http_get(&api, MAX_CATALOG_JSON_BYTES) {
                    Ok(bytes) => {
                        if let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(&bytes) {
                            let mut out = Vec::new();
                            for entry in arr.into_iter().take(80) {
                                if entry["type"].as_str() != Some("dir") {
                                    continue;
                                }
                                let Some(name) = entry["name"].as_str() else { continue };
                                if subpath.is_empty() && (name.starts_with('.') || IGNORED_ROOT_SKILL_DIRS.contains(&name)) {
                                    continue;
                                }
                                let desc = if src.id == "builtin-skills-pi" {
                                    pi_skill_known_description(name)
                                        .map(ToOwned::to_owned)
                                        .unwrap_or_else(|| format!("Official Pi skill `{name}` from {owner}/{repo}"))
                                } else {
                                    format!("Skill from {owner}/{repo}")
                                };
                                out.push(MarketplaceCatalogItemDto {
                                    id: name.to_owned(),
                                    kind: MarketplaceKind::Skill,
                                    source_id: src.id.clone(),
                                    source_name: src.name.clone(),
                                    name: humanize_slug(name),
                                    description: desc,
                                    version: "main".into(),
                                    author: owner.clone(),
                                    install_url: format!("https://github.com/{owner}/{repo}/tree/main/{tree_prefix}{name}"),
                                    mcp_command: None,
                                    mcp_args: Vec::new(),
                                    mcp_url: None,
                                    installed: false,
                                    installed_agents: Vec::new(),
                                    installed_global: false,
                                });
                            }
                            if !out.is_empty() {
                                return Ok(out);
                            }
                        }
                    }
                    Err(err) => last_err = Some(err),
                }
            }
        }
        return match last_err {
            Some(err) => Err(err),
            None => Ok(Vec::new()),
        };
    }

    let bytes = http_get(&src.url, MAX_CATALOG_JSON_BYTES)?;
    let val: Value = serde_json::from_slice(&bytes).map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, "invalid marketplace JSON"))?;
    Ok(parse_marketplace_json_with_branch(src, &val, "main"))
}

pub(super) fn parse_github_repo_slug(raw_url: &str) -> Option<(String, String)>
{
    let parsed = url::Url::parse(raw_url).ok()?;
    if !parsed.host_str()?.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let segs: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    if segs.len() < 2 {
        return None;
    }
    Some((segs[0].to_owned(), segs[1].trim_end_matches(".git").to_owned()))
}

pub(super) fn humanize_slug(slug: &str) -> String
{
    slug.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn resolve_entry_install_url(src: &MarketplaceSourceDto, entry: &Value, gh_repo: Option<&(String, String)>, default_branch: &str) -> String
{
    if let Some(s) = entry
        .get("source")
        .or_else(|| entry.get("url"))
        .or_else(|| entry.get("download_url"))
        .or_else(|| entry.get("path"))
        .and_then(Value::as_str)
    {
        let cleaned = strip_skill_md_suffix(s);
        return resolve_rel_or_abs_url(cleaned, src, gh_repo, default_branch);
    }
    if let Some(obj) = entry.get("source").and_then(Value::as_object) {
        let rel_path = obj
            .get("path")
            .and_then(Value::as_str)
            .map(|p| strip_skill_md_suffix(p).trim_start_matches("./").trim_matches('/'));
        if let Some(repo_url) = obj.get("url").and_then(Value::as_str) {
            let branch = obj.get("ref").and_then(Value::as_str).unwrap_or(default_branch);
            if let (Some((o, r)), Some(p)) = (parse_github_repo_slug(repo_url), rel_path) {
                return format!("https://github.com/{o}/{r}/tree/{branch}/{p}");
            }
            if repo_url.trim().starts_with("https://") {
                return repo_url.trim().trim_end_matches(".git").to_owned();
            }
            return src.url.clone();
        }
        if let (Some((o, r)), Some(p)) = (gh_repo, rel_path) {
            return format!("https://github.com/{o}/{r}/tree/{default_branch}/{p}");
        }
    }
    src.url.clone()
}

fn strip_skill_md_suffix(s: &str) -> &str
{
    s.trim().strip_suffix("/SKILL.md").or_else(|| s.trim().strip_suffix("/skill.md")).unwrap_or(s.trim())
}

fn resolve_rel_or_abs_url(raw: &str, src: &MarketplaceSourceDto, gh_repo: Option<&(String, String)>, default_branch: &str) -> String
{
    let trimmed = raw.trim();
    if trimmed.contains("://") {
        // Strictly allow HTTPS only for remote manifest install URLs (`L6`).
        if trimmed.starts_with("https://") {
            return trimmed.to_owned();
        }
        return src.url.clone();
    }
    let clean = trimmed.trim_start_matches("./").trim_matches('/');
    if clean.split('/').any(|seg| seg == "..") {
        return src.url.clone();
    }
    if let Some((owner, repo)) = gh_repo {
        if clean.is_empty() {
            return format!("https://github.com/{owner}/{repo}");
        }
        return format!("https://github.com/{owner}/{repo}/tree/{default_branch}/{clean}");
    }
    src.url.clone()
}

/// Dispatches specialized registry formats (MCP Registry v0, Antigravity Plugin Registry v2,
/// npm Pi Packages search) and generic JSON manifests (Codex Plugins, Antigravity Skills `catalog.json`).
#[cfg(test)]
pub(super) fn parse_marketplace_json(src: &MarketplaceSourceDto, val: &Value) -> Vec<MarketplaceCatalogItemDto>
{
    parse_marketplace_json_with_branch(src, val, "main")
}

pub(super) fn parse_marketplace_json_with_branch(src: &MarketplaceSourceDto, val: &Value, default_branch: &str) -> Vec<MarketplaceCatalogItemDto>
{
    if let Some(servers) = val.get("servers").and_then(Value::as_array) {
        if servers.first().is_some_and(|e| e.get("server").is_some()) {
            return parse_official_mcp_registry_json(src, servers);
        }
    }
    if let Some(objects) = val.get("objects").and_then(Value::as_array) {
        if objects.first().is_some_and(|e| e.get("package").is_some()) {
            return parse_npm_pi_packages_json(src, objects);
        }
    }
    if val.get("schemaVersion").is_some() {
        if let Some(plugins) = val.get("plugins").and_then(Value::as_array) {
            if plugins.first().is_some_and(|e| e.get("pluginName").is_some() || e.get("summary").is_some()) {
                return parse_antigravity_registry_json(src, plugins);
            }
        }
    }

    let gh_repo = parse_github_repo_slug(&src.url);
    let arr = val
        .get("plugins")
        .or_else(|| val.get("servers"))
        .or_else(|| val.get("mcp_servers"))
        .or_else(|| val.get("skills"))
        .or_else(|| val.get("items"))
        .and_then(Value::as_array)
        .or_else(|| val.as_array());
    let Some(entries) = arr else {
        return Vec::new();
    };

    let owner_default = val
        .pointer("/owner/name")
        .and_then(Value::as_str)
        .or_else(|| gh_repo.as_ref().map(|(o, _)| o.as_str()))
        .unwrap_or("")
        .to_owned();

    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();

    for entry in entries.iter().take(120) {
        // Skill bundle arrays (`"skills": ["./skills/foo", ...]`) used by some custom GitHub manifests.
        if src.kind == MarketplaceKind::Skill {
            if let Some(skill_paths) = entry.get("skills").and_then(Value::as_array) {
                let bundle_desc = entry.get("description").and_then(Value::as_str).unwrap_or("");
                let bundle_author = entry
                    .get("author")
                    .and_then(|a| a.as_str().or_else(|| a.get("name").and_then(Value::as_str)))
                    .unwrap_or(&owner_default);
                for sp in skill_paths {
                    let Some(raw_path) = sp.as_str().map(strip_skill_md_suffix).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let slug = raw_path.trim_end_matches('/').rsplit('/').next().unwrap_or(raw_path).trim();
                    if slug.is_empty() || !seen_ids.insert(slug.to_ascii_lowercase()) {
                        continue;
                    }
                    let install_url = resolve_rel_or_abs_url(raw_path, src, gh_repo.as_ref(), default_branch);
                    let desc = if bundle_desc.is_empty() {
                        format!("Skill `{slug}` from {}", src.name)
                    } else {
                        format!("{slug} — {bundle_desc}")
                    };
                    out.push(MarketplaceCatalogItemDto {
                        id: slug.to_owned(),
                        kind: MarketplaceKind::Skill,
                        source_id: src.id.clone(),
                        source_name: src.name.clone(),
                        name: humanize_slug(slug),
                        description: desc,
                        version: "1.0.0".into(),
                        author: bundle_author.to_owned(),
                        install_url,
                        mcp_command: None,
                        mcp_args: Vec::new(),
                        mcp_url: None,
                        installed: false,
                        installed_agents: Vec::new(),
                        installed_global: false,
                    });
                }
                continue;
            }
        }

        let Some(name) = entry.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("{}-{name}", src.id));
        if !seen_ids.insert(id.to_ascii_lowercase()) {
            continue;
        }
        let category = entry.get("category").and_then(Value::as_str).unwrap_or("");
        let mut desc = entry
            .get("description")
            .or_else(|| entry.get("summary"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if desc.is_empty() {
            if !category.is_empty() {
                desc = format!("{category} from {}", src.name);
            } else if let Some((o, r)) = &gh_repo {
                desc = format!("From {o}/{r}");
            }
        }
        let ver = entry.get("version").and_then(Value::as_str).unwrap_or("1.0.0").to_owned();
        let author = entry
            .get("author")
            .and_then(|a| a.as_str().or_else(|| a.get("name").and_then(Value::as_str)))
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| owner_default.clone());
        let install_url = resolve_entry_install_url(src, entry, gh_repo.as_ref(), default_branch);
        let mcp_command = entry
            .pointer("/mcp/command")
            .or_else(|| entry.get("command"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let mcp_args = entry
            .pointer("/mcp/args")
            .or_else(|| entry.get("args"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(ToOwned::to_owned)).collect())
            .unwrap_or_default();
        let mcp_url = entry.pointer("/mcp/url").or_else(|| entry.get("mcp_url")).and_then(Value::as_str).map(ToOwned::to_owned);
        let display_name = if !name.contains(' ') && name.contains('-') && matches!(src.kind, MarketplaceKind::Plugin | MarketplaceKind::Skill) {
            humanize_slug(name)
        } else {
            name.to_owned()
        };
        out.push(MarketplaceCatalogItemDto {
            id,
            kind: src.kind,
            source_id: src.id.clone(),
            source_name: src.name.clone(),
            name: display_name,
            description: desc,
            version: ver,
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

#[cfg(test)]
pub(super) fn clear_remote_cache_for_tests()
{
    if let Ok(mut guard) = remote_cache().lock() {
        guard.clear();
    }
}
