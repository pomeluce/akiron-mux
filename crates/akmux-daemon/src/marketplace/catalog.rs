//! Curated built-in fallback catalogs aligned with active official & ecosystem marketplaces (`#36`, `#46`):
//! - Plugins: OpenAI Codex Plugins (`openai/plugins`), Antigravity Plugins (`antigravity-plugin-registry`), Pi Agent Packages (npm `pi-package`)
//! - MCP: Official MCP Registry (`registry.modelcontextprotocol.io`) + core reference servers
//! - Skills: Antigravity Skills (`rmyndharis/antigravity-skills`) & Pi Agent Skills (`badlogic/pi-skills`)

use akmux_protocol::*;

pub(super) fn builtin_catalog_for(src: &MarketplaceSourceDto) -> Vec<MarketplaceCatalogItemDto>
{
    match src.id.as_str() {
        "builtin-plugins-official" => vec![
            mk_plugin(
                src,
                "builtin-plugins-official-linear",
                "Linear",
                "Search, create, and update Linear issues, projects, and initiatives directly from agent workflows.",
                "https://github.com/openai/plugins/tree/main/plugins/linear",
                "OpenAI Plugins",
            ),
            mk_plugin(
                src,
                "builtin-plugins-official-figma",
                "Figma",
                "Inspect Figma designs, extract component specs, and generate code from design frames.",
                "https://github.com/openai/plugins/tree/main/plugins/figma",
                "OpenAI Plugins",
            ),
            mk_plugin(
                src,
                "builtin-plugins-official-notion",
                "Notion",
                "Read, search, and update Notion docs, specs, and project databases.",
                "https://github.com/openai/plugins/tree/main/plugins/notion",
                "OpenAI Plugins",
            ),
            mk_plugin(
                src,
                "builtin-plugins-official-github",
                "GitHub",
                "Manage pull requests, review comments, issues, and repository workflows.",
                "https://github.com/openai/plugins/tree/main/plugins/github",
                "OpenAI Plugins",
            ),
        ],
        "builtin-plugins-antigravity" => vec![
            mk_plugin(
                src,
                "agy-antigravity-community-marketplace",
                "Antigravity Community Marketplace",
                "Browse, security-audit, install, and update community-made Google Antigravity plugins.",
                "https://github.com/Domush/antigravity-community-marketplace",
                "Domush",
            ),
            mk_plugin(
                src,
                "agy-antigravity-plugin-context-mode",
                "Context Mode",
                "Local-first context compression plugin that trims noisy build logs and terminal output.",
                "https://github.com/Domush/antigravity-plugin-context-mode",
                "Domush",
            ),
            mk_plugin(
                src,
                "agy-antigravity-quota-pulse",
                "Quota Pulse",
                "Antigravity quota monitor and token telemetry dashboard synced with official CLI quota.",
                "https://github.com/114514mtc-beep/antigravity-quota-usage-monitor",
                "Antigravity Community",
            ),
            mk_plugin(
                src,
                "agy-office-preview",
                "Office & PDF Preview",
                "Local offline MCP App plugin for previewing Word, Excel, PowerPoint, and PDF documents.",
                "https://github.com/1058772968-dotcom/antigravity-office-preview",
                "Antigravity Community",
            ),
        ],
        "builtin-plugins-pi" => vec![
            mk_plugin(
                src,
                "pi-pkg-pi-mcp-adapter",
                "pi-mcp-adapter",
                "MCP (Model Context Protocol) adapter extension for the Pi coding agent.",
                "https://github.com/nicobailon/pi-mcp-adapter",
                "nicopreme",
            ),
            mk_plugin(
                src,
                "pi-pkg-pi-ssh-remote",
                "pi-ssh-remote",
                "Remote SSH workspace routing and file execution extension for Pi coding agent.",
                "https://www.npmjs.com/search?q=keywords:pi-package",
                "Pi Community",
            ),
            mk_plugin(
                src,
                "pi-pkg-slop-review",
                "slop-review",
                "Native diff review window with inline agent comments for Pi, Codex, and multi-agent flows.",
                "https://github.com/dbachelder/slop-review",
                "dbachelder",
            ),
            mk_plugin(
                src,
                "pi-pkg-context-mode",
                "context-mode",
                "Sandbox and SQLite FTS5 tool-output compression package compatible with Pi coding agent.",
                "https://github.com/mksglu/context-mode",
                "mksglu",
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
        "builtin-skills-antigravity" => vec![
            mk_skill(
                src,
                "api-design-principles",
                "API Design Principles",
                "Master REST and GraphQL API design principles for intuitive, scalable, and maintainable interfaces.",
                "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/api-design-principles",
                "Antigravity Skills",
            ),
            mk_skill(
                src,
                "architecture-patterns",
                "Architecture Patterns",
                "Apply proven Clean, Hexagonal, and Domain-Driven Design patterns across backend services.",
                "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/architecture-patterns",
                "Antigravity Skills",
            ),
            mk_skill(
                src,
                "architect-review",
                "Architect Review",
                "Review system architecture for scalability, reliability, security boundaries, and maintainability.",
                "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/architect-review",
                "Antigravity Skills",
            ),
            mk_skill(
                src,
                "agent-orchestration-improve-agent",
                "Improve Agent",
                "Systematic improvement of existing agents through performance analysis, prompt engineering, and iteration.",
                "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/agent-orchestration-improve-agent",
                "Antigravity Skills",
            ),
            mk_skill(
                src,
                "accessibility-compliance-accessibility-audit",
                "Accessibility Audit",
                "Audit web and desktop apps for WCAG compliance, inclusive design, and assistive technology support.",
                "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/accessibility-compliance-accessibility-audit",
                "Antigravity Skills",
            ),
            mk_skill(
                src,
                "async-python-patterns",
                "Async Python Patterns",
                "Master Python asyncio, concurrent programming, structured task groups, and high-throughput I/O.",
                "https://github.com/rmyndharis/antigravity-skills/tree/main/skills/async-python-patterns",
                "Antigravity Skills",
            ),
        ],
        "builtin-skills-pi" => vec![
            mk_skill(
                src,
                "brave-search",
                "Brave Search",
                "Lightweight web search and content extraction via the Brave Search API without a browser.",
                "https://github.com/badlogic/pi-skills/tree/main/brave-search",
                "badlogic",
            ),
            mk_skill(
                src,
                "browser-tools",
                "Browser Tools",
                "Inspect and automate live Chrome/Chromium pages over DevTools Protocol from agent workflows.",
                "https://github.com/badlogic/pi-skills/tree/main/browser-tools",
                "badlogic",
            ),
            mk_skill(
                src,
                "youtube-transcript",
                "YouTube Transcript",
                "Fetch and summarize timestamped YouTube video transcripts directly inside coding sessions.",
                "https://github.com/badlogic/pi-skills/tree/main/youtube-transcript",
                "badlogic",
            ),
            mk_skill(
                src,
                "transcribe",
                "Transcribe Audio",
                "Convert speech audio files into accurate text transcripts for documentation and notes.",
                "https://github.com/badlogic/pi-skills/tree/main/transcribe",
                "badlogic",
            ),
            mk_skill(
                src,
                "vscode",
                "VS Code Diff & Navigation",
                "Open files, inspect diffs, and coordinate editor actions with VS Code.",
                "https://github.com/badlogic/pi-skills/tree/main/vscode",
                "badlogic",
            ),
            mk_skill(
                src,
                "gccli",
                "Google Calendar CLI",
                "Query, schedule, and update Google Calendar events from the command line.",
                "https://github.com/badlogic/pi-skills/tree/main/gccli",
                "badlogic",
            ),
            mk_skill(
                src,
                "gdcli",
                "Google Drive CLI",
                "Search, inspect, and download Google Drive documents and folders via CLI.",
                "https://github.com/badlogic/pi-skills/tree/main/gdcli",
                "badlogic",
            ),
            mk_skill(
                src,
                "gmcli",
                "Gmail CLI",
                "Search threads, read messages, and draft emails through the Gmail CLI.",
                "https://github.com/badlogic/pi-skills/tree/main/gmcli",
                "badlogic",
            ),
        ],
        _ => Vec::new(),
    }
}

pub(super) fn pi_skill_known_description(slug: &str) -> Option<&'static str>
{
    match slug {
        "brave-search" => Some("Lightweight web search and content extraction via the Brave Search API without a browser."),
        "browser-tools" => Some("Inspect and automate live Chrome/Chromium pages over DevTools Protocol from agent workflows."),
        "youtube-transcript" => Some("Fetch and summarize timestamped YouTube video transcripts directly inside coding sessions."),
        "transcribe" => Some("Convert speech audio files into accurate text transcripts for documentation and notes."),
        "vscode" => Some("Open files, inspect diffs, and coordinate editor actions with VS Code."),
        "gccli" => Some("Query, schedule, and update Google Calendar events from the command line."),
        "gdcli" => Some("Search, inspect, and download Google Drive documents and folders via CLI."),
        "gmcli" => Some("Search threads, read messages, and draft emails through the Gmail CLI."),
        _ => None,
    }
}

fn mk_plugin(src: &MarketplaceSourceDto, id: &str, name: &str, desc: &str, url: &str, author: &str) -> MarketplaceCatalogItemDto
{
    MarketplaceCatalogItemDto {
        id: id.into(),
        kind: MarketplaceKind::Plugin,
        source_id: src.id.clone(),
        source_name: src.name.clone(),
        name: name.into(),
        description: desc.into(),
        version: "1.0.0".into(),
        author: author.into(),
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

fn mk_skill(src: &MarketplaceSourceDto, id: &str, name: &str, desc: &str, url: &str, author: &str) -> MarketplaceCatalogItemDto
{
    MarketplaceCatalogItemDto {
        id: id.into(),
        kind: MarketplaceKind::Skill,
        source_id: src.id.clone(),
        source_name: src.name.clone(),
        name: name.into(),
        description: desc.into(),
        version: "1.0.0".into(),
        author: author.into(),
        install_url: url.into(),
        mcp_command: None,
        mcp_args: Vec::new(),
        mcp_url: None,
        installed: false,
        installed_agents: Vec::new(),
        installed_global: false,
    }
}
