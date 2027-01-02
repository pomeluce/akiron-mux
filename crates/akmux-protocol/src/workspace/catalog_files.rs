use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::domain::AgentKind;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModelInfo
{
    pub id: String,
    #[serde(default)]
    pub provider: Option<String>,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub default_thinking: Option<String>,
    #[serde(default)]
    pub supported_thinking_levels: Vec<String>,
    /// Optional mapping from thinking/effort tier label (e.g. `high`, `xhigh`) to
    /// exact native CLI model ID (used by Antigravity CLI whose variants have per-tier IDs).
    #[serde(default)]
    pub thinking_model_ids: BTreeMap<String, String>,
    #[serde(default)]
    pub is_default: bool,
    /// True when this entry represents Antigravity's multi-model Orchestrator reasoning mode.
    #[serde(default)]
    pub is_orchestrator: bool,
    /// Current Planner model configured for Orchestrator mode (native id or display label).
    #[serde(default)]
    pub orchestrator_planner: Option<String>,
    /// Current Executor model configured for Orchestrator mode (native id or display label).
    #[serde(default)]
    pub orchestrator_executor: Option<String>,
}

/// Planner & Executor model pair for Antigravity Orchestrator mode (`#2`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntigravityOrchestratorConfig
{
    #[serde(default)]
    pub planner: String,
    #[serde(default)]
    pub executor: String,
}

/// Global Antigravity CLI model selection synchronized with `~/.gemini/antigravity-cli/settings.json` (`#2`, `#8`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntigravityGlobalModelConfig
{
    /// Grouped base model ID (e.g. `gemini-4-neon`) or `orchestrator`.
    #[serde(default)]
    pub model: Option<String>,
    /// Effort tier for non-orchestrator models (e.g. `low`, `medium`, `high`, `xhigh`).
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// Native model ID / display label recorded in `settings.json`.
    #[serde(default)]
    pub native_model: Option<String>,
    /// Planner & Executor selections when using Orchestrator mode.
    #[serde(default)]
    pub orchestrator: Option<AntigravityOrchestratorConfig>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlashCommandSource
{
    #[default]
    AgentBuiltin,
    Skill,
    Extension,
    PromptTemplate,
    Workspace,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommandInfo
{
    /// Command identifier without leading `/`, e.g. `compact`, `skill:tdd`, `diff`.
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub source: SlashCommandSource,
    #[serde(default)]
    pub agent: Option<AgentKind>,
    #[serde(default)]
    pub argument_hint: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceFileGitStatus
{
    #[default]
    None,
    Modified,
    Added,
    Untracked,
    Deleted,
    Renamed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDirEntry
{
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub is_git_repo: bool,
    #[serde(default)]
    pub is_dir: bool,
    #[serde(default)]
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDirEntry
{
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub git_status: WorkspaceFileGitStatus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceFileContentKind
{
    #[default]
    Text,
    Image,
    Document,
    Binary,
    TooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDocumentPage
{
    pub page_number: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub mime_type: String,
    pub base64_data: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFilePreview
{
    pub rel_path: String,
    #[serde(default)]
    pub kind: WorkspaceFileContentKind,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub line_count: u32,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub base64_data: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub git_status: WorkspaceFileGitStatus,
    /// `true` when loaded outside the active project/session directory via `ReadHostFile`.
    #[serde(default)]
    pub is_external: bool,
    /// Canonical absolute host path when available (used for external display / Reveal / Open).
    #[serde(default)]
    pub full_path: Option<String>,
    /// Document format label (e.g. `"docx"`, `"xlsx"`, `"pptx"`, `"odt"`, `"pdf"`, `"html"`).
    #[serde(default)]
    pub document_format: Option<String>,
    /// High-fidelity rasterized document pages (PNG) rendered via native PDF/Office/Browser engines (`#39`).
    #[serde(default)]
    pub rendered_pages: Vec<WorkspaceDocumentPage>,
    /// Total document page count when known (`#39`).
    #[serde(default)]
    pub total_pages: Option<u32>,
    /// Name of the built-in visual renderer used (e.g. `"Built-in PDF"`).
    #[serde(default)]
    pub renderer_engine: Option<String>,
    /// Rich in-process structured document IR (Word pages, styled Excel sheets, 16:9 PPTX slides, `#43`).
    #[serde(default)]
    pub structured_doc: Option<super::WorkspaceStructuredDoc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillFileEntry
{
    pub rel_path: String,
    #[serde(default)]
    pub is_dir: bool,
    #[serde(default)]
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillPackageFile
{
    pub rel_path: String,
    pub content: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillScope
{
    #[default]
    SharedGlobal,
    AgentGlobal,
    Project,
    Builtin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillEntryDto
{
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub path: String,
    #[serde(default)]
    pub scope: SkillScope,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub owner_agent: Option<AgentKind>,
    #[serde(default)]
    pub enabled_for_agents: Vec<AgentKind>,
    #[serde(default)]
    pub validation_warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransportKind
{
    #[default]
    Stdio,
    Http,
}

/// Sanitized MCP server descriptor across enabled Agents (`9e`).
/// Never contains secret env values — only configured environment variable key names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerDto
{
    pub agent: AgentKind,
    pub name: String,
    #[serde(default)]
    pub transport: McpTransportKind,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub env_keys: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub source_path: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketplaceKind
{
    #[default]
    Plugin,
    Skill,
    Mcp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketplaceSourceDto
{
    pub id: String,
    pub kind: MarketplaceKind,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarketplaceCatalogItemDto
{
    pub id: String,
    pub kind: MarketplaceKind,
    pub source_id: String,
    pub source_name: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub install_url: String,
    #[serde(default)]
    pub mcp_command: Option<String>,
    #[serde(default)]
    pub mcp_args: Vec<String>,
    #[serde(default)]
    pub mcp_url: Option<String>,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub installed_agents: Vec<AgentKind>,
    #[serde(default)]
    pub installed_global: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPluginDto
{
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub agents: Vec<AgentKind>,
    #[serde(default)]
    pub config_summary: String,
    #[serde(default)]
    pub install_path: String,
}

fn default_true() -> bool
{
    true
}

/// Shared MIME type lookup for previewable images across daemon & desktop (`L8`).
pub fn image_mime_for_ext(ext: &str) -> Option<&'static str>
{
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

/// Shared MIME type inference for common attachments & workspace files (`L8`).
pub fn guess_mime_for_path(path: &std::path::Path) -> &'static str
{
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if let Some(img) = image_mime_for_ext(&ext) {
        return img;
    }
    match ext.as_str() {
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "md" | "markdown" => "text/markdown",
        "json" | "jsonl" => "application/json",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "xml" => "application/xml",
        "csv" => "text/csv",
        "zip" => "application/zip",
        "txt" | "log" | "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "java" | "c" | "cpp" | "h" | "hpp" | "sh" | "toml" | "yaml" | "yml" | "nix" => "text/plain",
        _ => "application/octet-stream",
    }
}
