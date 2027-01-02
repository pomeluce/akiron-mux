//! Unit tests for marketplace CRUD, legacy built-in pruning, slug matching, and multi-registry JSON parsing (`#36`, `#46`).

use serde_json::Value;

use super::remote::parse_marketplace_json;
use super::*;

#[test]
fn marketplace_crud_separation_and_slug_matching_work()
{
    let storage = DaemonStorage::open_in_memory().unwrap();
    let initial = list_marketplaces(&storage);
    assert_eq!(initial.len(), 6);
    assert!(initial.iter().any(|m| m.kind == MarketplaceKind::Plugin && m.url == "https://github.com/openai/plugins"));
    assert!(initial.iter().any(|m| m.kind == MarketplaceKind::Plugin && m.url.contains("antigravity-plugin-registry")));
    assert!(initial.iter().any(|m| m.kind == MarketplaceKind::Plugin && m.url.contains("keywords:pi-package")));
    assert!(initial
        .iter()
        .any(|m| m.kind == MarketplaceKind::Mcp && m.url.starts_with("https://registry.modelcontextprotocol.io/")));
    assert!(initial.iter().any(|m| m.kind == MarketplaceKind::Skill && m.url.contains("antigravity-skills")));
    assert!(initial.iter().any(|m| m.kind == MarketplaceKind::Skill && m.url.contains("badlogic/pi-skills")));
    assert!(!initial.iter().any(|m| m.url.contains("anthropics/skills")));

    // Retired builtin sources stored in older DBs must NOT resurrect on upgrade, while custom sources stay intact (`#46`).
    let mut legacy = initial.clone();
    legacy.push(MarketplaceSourceDto {
        id: "builtin-skills-official".into(),
        kind: MarketplaceKind::Skill,
        name: "Retired Builtin".into(),
        url: "https://github.com/legacy/retired".into(),
        builtin: true,
        enabled: true,
    });
    save_marketplaces(&storage, &legacy).unwrap();
    let migrated = list_marketplaces(&storage);
    assert_eq!(migrated.len(), 6);
    assert!(!migrated.iter().any(|m| m.id == "builtin-skills-official"));

    let added = add_marketplace(&storage, MarketplaceKind::Skill, "My Skills", "acme/agent-skills").unwrap();
    assert_eq!(added.len(), 7);
    assert_eq!(added[6].url, "https://github.com/acme/agent-skills");

    // Regression test (`#10`): names with `&`, spaces, and underscores collapse cleanly without `--`
    assert_eq!(slugify_skill_identifier("Release Notes & Changelog"), "release-notes-changelog");
    assert_eq!(slugify_skill_identifier("my_cool__skill!"), "my-cool-skill");

    let enabled = vec![AgentKind::Codex, AgentKind::Antigravity];
    let skill_codex_only = SkillEntryDto {
        id: "s1".into(),
        name: "api-design-principles".into(),
        description: String::new(),
        path: "/tmp/s1".into(),
        scope: SkillScope::AgentGlobal,
        read_only: false,
        owner_agent: Some(AgentKind::Codex),
        enabled_for_agents: vec![AgentKind::Codex],
        validation_warnings: vec![],
    };
    let skills = fetch_marketplace_catalog(&storage, MarketplaceKind::Skill, &[skill_codex_only], &[], &enabled);
    let sc = skills.iter().find(|s| s.id == "api-design-principles").unwrap();
    assert!(sc.installed);
    assert!(!sc.installed_global);
    assert_eq!(sc.installed_agents, vec![AgentKind::Codex]);
    assert!(!skills.iter().find(|s| s.id == "brave-search").unwrap().installed);

    let mcp_codex = McpServerDto {
        agent: AgentKind::Codex,
        name: "mcp-github".into(),
        transport: McpTransportKind::Stdio,
        command: Some("npx".into()),
        args: vec![],
        url: None,
        env_keys: vec![],
        enabled: true,
        source_path: String::new(),
    };
    let mcps = fetch_marketplace_catalog(&storage, MarketplaceKind::Mcp, &[], &[mcp_codex], &enabled);
    let gh = mcps.iter().find(|m| m.id == "mcp-github").unwrap();
    assert!(gh.installed);
    assert!(!gh.installed_global);
    assert_eq!(gh.installed_agents, vec![AgentKind::Codex]);
    assert!(mcps.iter().all(|m| m.kind == MarketplaceKind::Mcp));

    // Verify Codex, Antigravity Plugins v2, npm Pi Packages, Antigravity Skills catalog, and MCP Registry schemas (`#36`, `#46`).
    let openai_plugins: Value = serde_json::json!({
        "plugins": [
            { "name": "google-calendar", "category": "Productivity", "source": { "source": "local", "path": "./plugins/google-calendar" } }
        ]
    });
    let parsed_plugins = parse_marketplace_json(&initial[0], &openai_plugins);
    assert_eq!(parsed_plugins.len(), 1);
    assert_eq!(parsed_plugins[0].name, "Google Calendar");
    assert_eq!(parsed_plugins[0].install_url, "https://github.com/openai/plugins/tree/main/plugins/google-calendar");

    let agy_registry: Value = serde_json::json!({
        "schemaVersion": 2,
        "plugins": [
            { "id": "Domush/context-mode", "name": "Context Mode", "pluginName": "context-mode", "summary": "Trim logs", "version": "1.2.0", "author": { "login": "Domush" }, "score": 92.5 }
        ]
    });
    let parsed_agy = parse_marketplace_json(&initial[1], &agy_registry);
    assert_eq!(parsed_agy.len(), 1);
    assert_eq!(parsed_agy[0].id, "agy-context-mode");
    assert_eq!(parsed_agy[0].install_url, "https://github.com/Domush/context-mode");

    let pi_npm: Value = serde_json::json!({
        "objects": [
            { "package": { "name": "pi-mcp-adapter", "version": "7.0.1", "description": "MCP adapter for Pi", "publisher": { "username": "nicopreme" }, "links": { "repository": "git+https://github.com/nicobailon/pi-mcp-adapter.git" } } }
        ]
    });
    let parsed_pi = parse_marketplace_json(&initial[2], &pi_npm);
    assert_eq!(parsed_pi.len(), 1);
    assert_eq!(parsed_pi[0].name, "pi-mcp-adapter");
    assert_eq!(parsed_pi[0].install_url, "https://github.com/nicobailon/pi-mcp-adapter");

    let agy_skills: Value = serde_json::json!({
        "total": 1,
        "skills": [
            { "id": "api-design-principles", "name": "api-design-principles", "description": "REST and GraphQL guide", "path": "skills/api-design-principles/SKILL.md" }
        ]
    });
    let parsed_skills = parse_marketplace_json(&initial[4], &agy_skills);
    assert_eq!(parsed_skills.len(), 1);
    assert_eq!(parsed_skills[0].id, "api-design-principles");
    assert_eq!(
        parsed_skills[0].install_url,
        "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/api-design-principles"
    );

    let mcp_registry: Value = serde_json::json!({
        "servers": [
            {
                "server": {
                    "name": "io.example/weather",
                    "title": "Weather MCP",
                    "description": "Forecast tools",
                    "version": "1.2.0",
                    "remotes": [{ "type": "streamable-http", "url": "https://weather.example/mcp" }]
                },
                "_meta": { "io.modelcontextprotocol.registry/official": { "isLatest": true, "status": "active" } }
            },
            {
                "server": {
                    "name": "io.example/cli-tool",
                    "description": "CLI MCP",
                    "packages": [{ "registryType": "npm", "identifier": "@example/cli-mcp" }]
                }
            }
        ]
    });
    let parsed_mcp = parse_marketplace_json(&initial[3], &mcp_registry);
    assert_eq!(parsed_mcp.len(), 2);
    assert_eq!(parsed_mcp[0].mcp_url.as_deref(), Some("https://weather.example/mcp"));
    assert_eq!(parsed_mcp[1].mcp_command.as_deref(), Some("npx"));
    assert_eq!(parsed_mcp[1].mcp_args, vec!["-y", "@example/cli-mcp"]);
}

#[test]
fn marketplace_security_negative_cache_branch_and_dedup_invariants_hold()
{
    use std::sync::atomic::{AtomicUsize, Ordering};

    // L6: reject `.` and `..` traversal in `owner/repo` shorthand.
    assert!(normalize_marketplace_url("../evil").is_err());
    assert!(normalize_marketplace_url("acme/..").is_err());
    assert!(normalize_marketplace_url("./repo").is_err());
    assert!(normalize_marketplace_url("http://insecure.example/m.json").is_err());

    // L6: master branch manifest resolves relative paths under `/tree/master/`, strips `/SKILL.md`, and rejects `http://` install URLs.
    let custom_src = MarketplaceSourceDto {
        id: "mkt-custom".into(),
        kind: MarketplaceKind::Skill,
        name: "Custom".into(),
        url: "https://github.com/acme/custom-skills".into(),
        builtin: false,
        enabled: true,
    };
    let master_manifest = br#"{
        "skills": [
            { "skills": ["./skills/deploy/SKILL.md"] },
            { "name": "evil", "url": "http://evil.example/payload.zip" }
        ]
    }"#;
    let calls = AtomicUsize::new(0);
    let mock_get = |url: &str, _max: usize| -> Result<Vec<u8>, RpcError> {
        calls.fetch_add(1, Ordering::SeqCst);
        if url.ends_with("/master/marketplace.json") {
            Ok(master_manifest.to_vec())
        } else {
            Err(RpcError::new(RpcErrorCode::NotFound, "404"))
        }
    };
    let fetched = remote::fetch_remote_marketplace_items_with(&custom_src, &mock_get).unwrap();
    assert_eq!(fetched.len(), 2);
    assert_eq!(fetched[0].id, "deploy");
    assert_eq!(fetched[0].install_url, "https://github.com/acme/custom-skills/tree/master/skills/deploy");
    assert_eq!(fetched[1].install_url, custom_src.url, "non-HTTPS install_url must fall back to source URL");

    // A4: negative caching prevents repeated network hits for unreachable sources.
    remote::clear_remote_cache_for_tests();
    let fail_calls = AtomicUsize::new(0);
    let failing_src = MarketplaceSourceDto {
        id: "mkt-offline".into(),
        kind: MarketplaceKind::Plugin,
        name: "Offline".into(),
        url: "https://offline.example/registry.json".into(),
        builtin: false,
        enabled: true,
    };
    let fail_get = |_url: &str, _max: usize| -> Result<Vec<u8>, RpcError> {
        fail_calls.fetch_add(1, Ordering::SeqCst);
        Err(RpcError::new(RpcErrorCode::Timeout, "offline"))
    };
    assert!(remote::fetch_remote_marketplace_items_cached_with(&failing_src, &fail_get, true).is_err());
    assert!(remote::fetch_remote_marketplace_items_cached_with(&failing_src, &fail_get, true).is_err());
    assert_eq!(fail_calls.load(Ordering::SeqCst), 1, "second call within negative TTL must be served from cache");

    // L6: MCP Registry disambiguates colliding short names across namespaces.
    let initial = default_builtin_marketplaces();
    let colliding_mcp: Value = serde_json::json!({
        "servers": [
            { "server": { "name": "io.alpha/search", "remotes": [{ "url": "https://a.example/mcp" }] } },
            { "server": { "name": "io.beta/search", "remotes": [{ "url": "https://b.example/mcp" }] } }
        ]
    });
    let parsed = parse_marketplace_json(&initial[3], &colliding_mcp);
    assert_eq!(parsed.len(), 2);
    assert_ne!(parsed[0].id, parsed[1].id);
}
