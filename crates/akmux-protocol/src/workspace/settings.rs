use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{BrowserAgentPermissionMode, BrowserSitePermissions, UrlOpenTarget};
use crate::automation::{BrowserViewportPreset, MissedRunPolicy, UnattendedPolicy};
use crate::domain::{AgentKind, ApprovalPermissionMode};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostWorkspaceSettings
{
    #[serde(default)]
    pub general_root_dir: String,
    #[serde(default)]
    pub default_agent: Option<AgentKind>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub default_thinking: Option<String>,
    #[serde(default)]
    pub default_permission_mode: ApprovalPermissionMode,
    #[serde(default = "default_worktree_prefix")]
    pub worktree_branch_prefix: String,
    #[serde(default)]
    pub worktree_auto_cleanup: bool,
    #[serde(default = "default_true")]
    pub worktree_auto_setup_hook: bool,
    /// Opt-in toggle for the built-in standalone CEF Chromium runtime (`#9`, disabled by default).
    #[serde(default)]
    pub browser_runtime_enabled: bool,
    #[serde(default)]
    pub chromium_path_override: Option<String>,
    #[serde(default = "default_browser_max")]
    pub browser_max_instances: u32,
    #[serde(default = "default_browser_idle")]
    pub browser_idle_ttl_mins: u32,
    #[serde(default)]
    pub browser_allowed_origins: Vec<String>,
    #[serde(default)]
    pub browser_permission_mode: BrowserAgentPermissionMode,
    #[serde(default)]
    pub browser_proxy_url: Option<String>,
    #[serde(default)]
    pub browser_allow_eval: bool,
    #[serde(default)]
    pub browser_default_viewport: BrowserViewportPreset,
    #[serde(default = "default_search_engine")]
    pub browser_search_engine: String,
    #[serde(default)]
    pub browser_extensions_dirs: Vec<String>,
    #[serde(default)]
    pub browser_web_url_target: UrlOpenTarget,
    #[serde(default)]
    pub browser_local_url_target: UrlOpenTarget,
    #[serde(default = "default_true")]
    pub browser_show_full_url: bool,
    #[serde(default = "default_true")]
    pub browser_annotate_screenshots: bool,
    #[serde(default)]
    pub browser_download_dir: Option<String>,
    #[serde(default)]
    pub browser_ask_download_location: bool,
    #[serde(default)]
    pub browser_developer_mode: bool,
    #[serde(default = "default_true")]
    pub browser_default_site_tools: bool,
    #[serde(default)]
    pub browser_site_permissions: BrowserSitePermissions,
    #[serde(default = "default_true")]
    pub code_review_navigation: bool,
    #[serde(default = "default_auto_lang")]
    pub code_review_language: String,
    #[serde(default)]
    pub code_review_default_split: bool,
    #[serde(default)]
    pub code_review_guidelines: String,
    #[serde(default)]
    pub project_review_rules: BTreeMap<String, String>,
    #[serde(default)]
    pub schedule_default_unattended: UnattendedPolicy,
    #[serde(default)]
    pub schedule_default_missed_run: MissedRunPolicy,
    #[serde(default = "default_true")]
    pub schedule_default_workspace_mcp: bool,
    #[serde(default)]
    pub push_bridge_url: Option<String>,
}

fn default_worktree_prefix() -> String
{
    "akmux/".into()
}

fn default_browser_max() -> u32
{
    3
}

fn default_browser_idle() -> u32
{
    15
}

fn default_true() -> bool
{
    true
}

fn default_search_engine() -> String
{
    "https://www.bing.com/search?q={query}".into()
}

fn default_auto_lang() -> String
{
    "auto".into()
}

impl Default for HostWorkspaceSettings
{
    fn default() -> Self
    {
        Self {
            general_root_dir: String::new(),
            default_agent: None,
            default_model: None,
            default_thinking: None,
            default_permission_mode: ApprovalPermissionMode::AutoEdit,
            worktree_branch_prefix: default_worktree_prefix(),
            worktree_auto_cleanup: false,
            worktree_auto_setup_hook: true,
            browser_runtime_enabled: false,
            chromium_path_override: None,
            browser_max_instances: default_browser_max(),
            browser_idle_ttl_mins: default_browser_idle(),
            browser_allowed_origins: Vec::new(),
            browser_permission_mode: BrowserAgentPermissionMode::LocalhostOnly,
            browser_proxy_url: None,
            browser_allow_eval: false,
            browser_default_viewport: BrowserViewportPreset::Auto,
            browser_search_engine: default_search_engine(),
            browser_extensions_dirs: Vec::new(),
            browser_web_url_target: UrlOpenTarget::BuiltIn,
            browser_local_url_target: UrlOpenTarget::BuiltIn,
            browser_show_full_url: true,
            browser_annotate_screenshots: true,
            browser_download_dir: None,
            browser_ask_download_location: false,
            browser_developer_mode: false,
            browser_default_site_tools: true,
            browser_site_permissions: BrowserSitePermissions::default(),
            code_review_navigation: true,
            code_review_language: default_auto_lang(),
            code_review_default_split: false,
            code_review_guidelines: String::new(),
            project_review_rules: BTreeMap::new(),
            schedule_default_unattended: UnattendedPolicy::ReadOnly,
            schedule_default_missed_run: MissedRunPolicy::Skip,
            schedule_default_workspace_mcp: true,
            push_bridge_url: None,
        }
    }
}
