//! Curated built-in fallback catalogs aligned with active official marketplaces (`#36`):
//! - Plugins: `openai/plugins` (`.agents/plugins/marketplace.json`)
//! - MCP: Official MCP Registry (`registry.modelcontextprotocol.io`) + core reference servers
//! - Skills: `anthropics/skills` (active open Agent Skills standard; replaces deprecated `openai/skills`)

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
                "skill-creator",
                "Skill Creator",
                "Guide and workflow for designing, structuring, and evaluating reusable Agent Skills.",
                "https://github.com/anthropics/skills/tree/main/skills/skill-creator",
                "Anthropic",
            ),
            mk_skill(
                src,
                "mcp-builder",
                "MCP Builder",
                "Step-by-step guide for building reliable Model Context Protocol (MCP) servers and tools.",
                "https://github.com/anthropics/skills/tree/main/skills/mcp-builder",
                "Anthropic",
            ),
            mk_skill(
                src,
                "frontend-design",
                "Frontend Design",
                "Craft distinctive, production-grade web interfaces with strong typography and layout.",
                "https://github.com/anthropics/skills/tree/main/skills/frontend-design",
                "Anthropic",
            ),
            mk_skill(
                src,
                "doc-coauthoring",
                "Doc Coauthoring",
                "Structured collaborative workflow for drafting technical specs, RFCs, and release notes.",
                "https://github.com/anthropics/skills/tree/main/skills/doc-coauthoring",
                "Anthropic",
            ),
            mk_skill(
                src,
                "docx",
                "DOCX Document Suite",
                "Create, inspect, and edit Word (.docx) documents with preserved formatting and tables.",
                "https://github.com/anthropics/skills/tree/main/skills/docx",
                "Anthropic",
            ),
            mk_skill(
                src,
                "pdf",
                "PDF Document Suite",
                "Extract text/tables, fill forms, merge, split, and generate high-fidelity PDF files.",
                "https://github.com/anthropics/skills/tree/main/skills/pdf",
                "Anthropic",
            ),
        ],
        _ => Vec::new(),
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
