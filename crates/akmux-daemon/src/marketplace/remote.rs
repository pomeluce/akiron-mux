//! Remote marketplace fetchers & multi-format manifest parsers (`#36`):
//! - OpenAI Codex Plugins (`.agents/plugins/marketplace.json`)
//! - Anthropic Agent Skills & Official Plugins (`.claude-plugin/marketplace.json` with `skills` expansion & `source` objects)
//! - Official MCP Registry API (`https://registry.modelcontextprotocol.io/v0/servers`)
//! - Generic GitHub `skills/` directory & flat JSON manifests

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use akmux_protocol::*;
use serde_json::Value;

const MAX_CATALOG_JSON_BYTES: usize = 2 * 1024 * 1024;
const REMOTE_CACHE_TTL: Duration = Duration::from_secs(600);

type CacheKey = (String, String, MarketplaceKind);
type RemoteCacheMap = HashMap<CacheKey, (Instant, Vec<MarketplaceCatalogItemDto>)>;

fn remote_cache() -> &'static Mutex<RemoteCacheMap>
{
    static CACHE: OnceLock<Mutex<RemoteCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn fetch_remote_marketplace_items_cached(src: &MarketplaceSourceDto) -> Result<Vec<MarketplaceCatalogItemDto>, RpcError>
{
    let key = (src.id.clone(), src.url.clone(), src.kind);
    if let Ok(guard) = remote_cache().lock() {
        if let Some((ts, cached)) = guard.get(&key) {
            if ts.elapsed() < REMOTE_CACHE_TTL {
                return Ok(cached.clone());
            }
        }
    }
    let fetched = fetch_remote_marketplace_items(src)?;
    if !fetched.is_empty() {
        if let Ok(mut guard) = remote_cache().lock() {
            if guard.len() > 64 {
                guard.clear();
            }
            guard.insert(key, (Instant::now(), fetched.clone()));
        }
    }
    Ok(fetched)
}

pub(super) fn fetch_remote_marketplace_items(src: &MarketplaceSourceDto) -> Result<Vec<MarketplaceCatalogItemDto>, RpcError>
{
    if let Some((owner, repo)) = parse_github_repo_slug(&src.url) {
        let candidates = [
            format!("https://raw.githubusercontent.com/{owner}/{repo}/main/.agents/plugins/marketplace.json"),
            format!("https://raw.githubusercontent.com/{owner}/{repo}/main/.claude-plugin/marketplace.json"),
            format!("https://raw.githubusercontent.com/{owner}/{repo}/main/marketplace.json"),
            format!("https://raw.githubusercontent.com/{owner}/{repo}/master/marketplace.json"),
        ];
        for candidate in candidates {
            if let Ok(bytes) = crate::archive::download_https_bytes(&candidate, MAX_CATALOG_JSON_BYTES) {
                if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                    let parsed = parse_marketplace_json(src, &val);
                    if !parsed.is_empty() {
                        return Ok(parsed);
                    }
                }
            }
        }
        if src.kind == MarketplaceKind::Skill {
            let api = format!("https://api.github.com/repos/{owner}/{repo}/contents/skills");
            if let Ok(bytes) = crate::archive::download_https_bytes(&api, MAX_CATALOG_JSON_BYTES) {
                if let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(&bytes) {
                    let mut out = Vec::new();
                    for entry in arr.into_iter().take(60) {
                        if entry["type"].as_str() == Some("dir") {
                            if let Some(name) = entry["name"].as_str() {
                                out.push(MarketplaceCatalogItemDto {
                                    id: name.to_owned(),
                                    kind: MarketplaceKind::Skill,
                                    source_id: src.id.clone(),
                                    source_name: src.name.clone(),
                                    name: humanize_slug(name),
                                    description: format!("Skill from {owner}/{repo}"),
                                    version: "main".into(),
                                    author: owner.clone(),
                                    install_url: format!("https://github.com/{owner}/{repo}/tree/main/skills/{name}"),
                                    mcp_command: None,
                                    mcp_args: Vec::new(),
                                    mcp_url: None,
                                    installed: false,
                                    installed_agents: Vec::new(),
                                    installed_global: false,
                                });
                            }
                        }
                    }
                    return Ok(out);
                }
            }
        }
        return Ok(Vec::new());
    }

    let bytes = crate::archive::download_https_bytes(&src.url, MAX_CATALOG_JSON_BYTES)?;
    let val: Value = serde_json::from_slice(&bytes).map_err(|_| RpcError::new(RpcErrorCode::InvalidRequest, "invalid marketplace JSON"))?;
    Ok(parse_marketplace_json(src, &val))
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

fn humanize_slug(slug: &str) -> String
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

fn resolve_entry_install_url(src: &MarketplaceSourceDto, entry: &Value, gh_repo: Option<&(String, String)>) -> String
{
    if let Some(s) = entry
        .get("source")
        .or_else(|| entry.get("url"))
        .or_else(|| entry.get("download_url"))
        .and_then(Value::as_str)
    {
        return resolve_rel_or_abs_url(s, src, gh_repo);
    }
    if let Some(obj) = entry.get("source").and_then(Value::as_object) {
        let rel_path = obj.get("path").and_then(Value::as_str).map(|p| p.trim_start_matches("./").trim_matches('/'));
        if let Some(repo_url) = obj.get("url").and_then(Value::as_str) {
            let branch = obj.get("ref").and_then(Value::as_str).unwrap_or("main");
            if let (Some((o, r)), Some(p)) = (parse_github_repo_slug(repo_url), rel_path) {
                return format!("https://github.com/{o}/{r}/tree/{branch}/{p}");
            }
            return repo_url.trim_end_matches(".git").to_owned();
        }
        if let (Some((o, r)), Some(p)) = (gh_repo, rel_path) {
            return format!("https://github.com/{o}/{r}/tree/main/{p}");
        }
    }
    src.url.clone()
}

fn resolve_rel_or_abs_url(raw: &str, src: &MarketplaceSourceDto, gh_repo: Option<&(String, String)>) -> String
{
    let trimmed = raw.trim();
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return trimmed.to_owned();
    }
    let clean = trimmed.trim_start_matches("./").trim_matches('/');
    if let Some((owner, repo)) = gh_repo {
        if clean.is_empty() {
            return format!("https://github.com/{owner}/{repo}");
        }
        return format!("https://github.com/{owner}/{repo}/tree/main/{clean}");
    }
    src.url.clone()
}

/// Parses Official MCP Registry v0/v0.1 (`{"servers":[{"server":{...},"_meta":{...}}]}`),
/// Anthropic `.claude-plugin/marketplace.json` (including bundled `"skills"` arrays),
/// OpenAI `.agents/plugins/marketplace.json`, and generic marketplace JSON manifests.
pub(super) fn parse_marketplace_json(src: &MarketplaceSourceDto, val: &Value) -> Vec<MarketplaceCatalogItemDto>
{
    if let Some(servers) = val.get("servers").and_then(Value::as_array) {
        if servers.first().is_some_and(|e| e.get("server").is_some()) {
            return parse_official_mcp_registry_json(src, servers);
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
        // Anthropic `.claude-plugin/marketplace.json` skill bundles list individual skill paths under `"skills": ["./skills/xlsx", ...]`.
        if src.kind == MarketplaceKind::Skill {
            if let Some(skill_paths) = entry.get("skills").and_then(Value::as_array) {
                let bundle_desc = entry.get("description").and_then(Value::as_str).unwrap_or("");
                let bundle_author = entry
                    .get("author")
                    .and_then(|a| a.as_str().or_else(|| a.get("name").and_then(Value::as_str)))
                    .unwrap_or(&owner_default);
                for sp in skill_paths {
                    let Some(raw_path) = sp.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                        continue;
                    };
                    let slug = raw_path.trim_end_matches('/').rsplit('/').next().unwrap_or(raw_path).trim();
                    if slug.is_empty() || !seen_ids.insert(slug.to_ascii_lowercase()) {
                        continue;
                    }
                    let install_url = resolve_rel_or_abs_url(raw_path, src, gh_repo.as_ref());
                    let desc = if bundle_desc.is_empty() {
                        format!("Official skill `{slug}` from {}", src.name)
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
        let mut desc = entry.get("description").and_then(Value::as_str).unwrap_or("").trim().to_owned();
        if desc.is_empty() {
            if !category.is_empty() {
                desc = format!("{category} plugin from {}", src.name);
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
        let install_url = resolve_entry_install_url(src, entry, gh_repo.as_ref());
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
        out.push(MarketplaceCatalogItemDto {
            id,
            kind: src.kind,
            source_id: src.id.clone(),
            source_name: src.name.clone(),
            name: if src.kind == MarketplaceKind::Plugin && !name.contains(' ') && name.contains('-') {
                humanize_slug(name)
            } else {
                name.to_owned()
            },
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

fn parse_official_mcp_registry_json(src: &MarketplaceSourceDto, entries: &[Value]) -> Vec<MarketplaceCatalogItemDto>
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
        let canonical_id = format!("mcp-{short_id}");
        if !seen.insert(canonical_id.to_ascii_lowercase()) {
            continue;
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
