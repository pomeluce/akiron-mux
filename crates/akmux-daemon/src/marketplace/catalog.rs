//! Built-in curated catalogs and remote GitHub/JSON marketplace fetchers (`#3`, `#7`, `#10`).

use akmux_protocol::*;
use serde_json::Value;

const MAX_CATALOG_JSON_BYTES: usize = 2 * 1024 * 1024;

pub(super) fn builtin_catalog_for(src: &MarketplaceSourceDto) -> Vec<MarketplaceCatalogItemDto>
{
    match src.id.as_str() {
        "builtin-plugins-official" => vec![
            mk_plugin(
                src,
                "plugin-pr-review",
                "PR Review Workflow",
                "Automated pull-request diff summarization, lint checks, and review comment templates.",
                "https://github.com/openai/codex",
            ),
            mk_plugin(
                src,
                "plugin-release-changelog",
                "Release & Changelog Assistant",
                "Generates categorized changelogs, version bumps, and release verification checklists.",
                "https://github.com/openai/codex",
            ),
            mk_plugin(
                src,
                "plugin-test-guardian",
                "Test Coverage Guardian",
                "Tracks failing tests, flaky suites, and missing regression coverage across commits.",
                "https://github.com/openai/codex",
            ),
            mk_plugin(
                src,
                "plugin-security-audit",
                "Security & Secret Audit",
                "Scans workspace diffs for secret leaks, unsafe shell quoting, and permission regressions.",
                "https://github.com/openai/codex",
            ),
        ],
        "builtin-mcp-official" => vec![
            mk_mcp(
                src,
                "mcp-filesystem",
                "Filesystem",
                "Read, search, and edit local workspace files via MCP.",
                "npx",
                &["-y", "@modelcontextprotocol/server-filesystem", "."],
            ),
            mk_mcp(
                src,
                "mcp-github",
                "GitHub",
                "Inspect pull requests, issues, diffs, and repositories via GitHub API.",
                "npx",
                &["-y", "@modelcontextprotocol/server-github"],
            ),
            mk_mcp(
                src,
                "mcp-fetch",
                "Web Fetch",
                "Fetch and convert web documentation into clean Markdown for agents.",
                "uvx",
                &["mcp-server-fetch"],
            ),
            mk_mcp(
                src,
                "mcp-memory",
                "Knowledge Memory",
                "Persistent local knowledge-graph memory shared across sessions.",
                "npx",
                &["-y", "@modelcontextprotocol/server-memory"],
            ),
            mk_mcp(
                src,
                "mcp-playwright",
                "Playwright",
                "Automated browser testing and accessibility tree inspection.",
                "npx",
                &["-y", "@playwright/mcp@latest"],
            ),
            mk_mcp(
                src,
                "mcp-context7",
                "Context7 Docs",
                "Up-to-date library API documentation lookup directly inside prompts.",
                "npx",
                &["-y", "@upstash/context7-mcp@latest"],
            ),
        ],
        "builtin-skills-official" => vec![
            mk_skill(
                src,
                "code-review-checklist",
                "Structured Code Review",
                "Two-axis code review checking architecture, edge cases, and test coverage.",
                "https://github.com/openai/skills",
            ),
            mk_skill(
                src,
                "release-notes-writer",
                "Release Notes & Changelog",
                "Summarizes recent commits and PRs into clean user-facing release notes.",
                "https://github.com/openai/skills",
            ),
            mk_skill(
                src,
                "bug-root-cause",
                "Root Cause Diagnosis",
                "Hypothesis-driven debugging loop with minimal repro and regression tests.",
                "https://github.com/openai/skills",
            ),
            mk_skill(
                src,
                "refactor-deep-module",
                "Deep Module Refactor",
                "Identifies shallow wrappers, reduces duplication, and sharpens module seams.",
                "https://github.com/openai/skills",
            ),
        ],
        _ => Vec::new(),
    }
}

fn mk_plugin(src: &MarketplaceSourceDto, id: &str, name: &str, desc: &str, url: &str) -> MarketplaceCatalogItemDto
{
    MarketplaceCatalogItemDto {
        id: id.into(),
        kind: MarketplaceKind::Plugin,
        source_id: src.id.clone(),
        source_name: src.name.clone(),
        name: name.into(),
        description: desc.into(),
        version: "1.0.0".into(),
        author: "Official".into(),
        install_url: url.into(),
        mcp_command: None,
        mcp_args: Vec::new(),
        mcp_url: None,
        installed: false,
        installed_agents: Vec::new(),
        installed_global: false,
    }
}

fn mk_mcp(src: &MarketplaceSourceDto, id: &str, name: &str, desc: &str, cmd: &str, args: &[&str]) -> MarketplaceCatalogItemDto
{
    MarketplaceCatalogItemDto {
        id: id.into(),
        kind: MarketplaceKind::Mcp,
        source_id: src.id.clone(),
        source_name: src.name.clone(),
        name: name.into(),
        description: desc.into(),
        version: "latest".into(),
        author: "Official".into(),
        install_url: src.url.clone(),
        mcp_command: Some(cmd.into()),
        mcp_args: args.iter().map(|s| (*s).to_owned()).collect(),
        mcp_url: None,
        installed: false,
        installed_agents: Vec::new(),
        installed_global: false,
    }
}

fn mk_skill(src: &MarketplaceSourceDto, id: &str, name: &str, desc: &str, url: &str) -> MarketplaceCatalogItemDto
{
    MarketplaceCatalogItemDto {
        id: id.into(),
        kind: MarketplaceKind::Skill,
        source_id: src.id.clone(),
        source_name: src.name.clone(),
        name: name.into(),
        description: desc.into(),
        version: "1.0.0".into(),
        author: "Community".into(),
        install_url: url.into(),
        mcp_command: None,
        mcp_args: Vec::new(),
        mcp_url: None,
        installed: false,
        installed_agents: Vec::new(),
        installed_global: false,
    }
}

pub(super) fn fetch_remote_marketplace_items(src: &MarketplaceSourceDto) -> Result<Vec<MarketplaceCatalogItemDto>, RpcError>
{
    if let Some((owner, repo)) = parse_github_repo_slug(&src.url) {
        for candidate in [
            format!("https://raw.githubusercontent.com/{owner}/{repo}/main/.claude-plugin/marketplace.json"),
            format!("https://raw.githubusercontent.com/{owner}/{repo}/main/marketplace.json"),
            format!("https://raw.githubusercontent.com/{owner}/{repo}/master/marketplace.json"),
        ] {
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
                                    id: format!("{}-{name}", src.id),
                                    kind: MarketplaceKind::Skill,
                                    source_id: src.id.clone(),
                                    source_name: src.name.clone(),
                                    name: name.to_owned(),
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

fn parse_github_repo_slug(raw_url: &str) -> Option<(String, String)>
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

pub(super) fn parse_marketplace_json(src: &MarketplaceSourceDto, val: &Value) -> Vec<MarketplaceCatalogItemDto>
{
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
    let mut out = Vec::new();
    for entry in entries.iter().take(120) {
        let Some(name) = entry.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("{}-{name}", src.id));
        let desc = entry.get("description").and_then(Value::as_str).unwrap_or("").to_owned();
        let ver = entry.get("version").and_then(Value::as_str).unwrap_or("1.0.0").to_owned();
        let author = entry
            .get("author")
            .and_then(|a| a.as_str().or_else(|| a.get("name").and_then(Value::as_str)))
            .unwrap_or("")
            .to_owned();
        let install_url = entry
            .get("source")
            .or_else(|| entry.get("url"))
            .or_else(|| entry.get("download_url"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| src.url.clone());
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
            name: name.to_owned(),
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
