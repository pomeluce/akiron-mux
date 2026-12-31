//! Single-slot window overlay stack enum (`SH-03`).

use akmux_protocol::{AgentKind, MarketplaceCatalogItemDto, MarketplaceKind, SkillScope};

/// Batch operation kind for `ActiveOverlay::ConfirmBatchThreadAction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchThreadActionKind
{
    Archive,
    Restore,
    Delete,
}

/// Single-slot window overlay stack (`SH-03`). At most one popover/modal is open at a time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ActiveOverlay
{
    #[default]
    None,
    HostPicker
    {
        anchor: &'static str,
    },
    OfficialQuotaPopover
    {
        anchor_key: String,
    },
    SearchPalette,
    MermaidLightbox
    {
        code: String,
        kind_label: String,
    },
    NewGroupPopover
    {
        anchor_key: String,
    },
    SessionSectionMenu
    {
        anchor_key: String,
    },
    ProjectSectionMenu
    {
        anchor_key: String,
    },
    DiscoveredSectionMenu
    {
        anchor_key: String,
    },
    DiscoveredGroupMenu
    {
        cwd: String,
        folder_name: String,
        anchor_key: String,
    },
    DiffScopeMenu
    {
        anchor_key: String,
    },
    FileTreeContextMenu
    {
        rel_path: String,
        is_dir: bool,
        anchor_key: String,
    },
    RightTabMenu
    {
        tab_id: String,
        anchor_key: String,
    },
    SettingsDropdown
    {
        key: String,
        anchor_key: String,
        searchable: bool,
    },
    ConfirmDeleteGroup
    {
        group_id: String,
        group_name: String,
    },
    AddProjectModal,
    EditProjectAliasModal
    {
        project_id: String,
    },
    EditProjectHookModal
    {
        project_id: String,
    },
    ConfirmRemoveProject
    {
        project_id: String,
        project_name: String,
    },
    GroupMenu
    {
        group_id: String,
        anchor_key: String,
    },
    ProjectMenu
    {
        project_id: String,
        anchor_key: String,
    },
    ThreadMenu
    {
        thread_id: String,
        anchor_key: String,
    },
    ConfirmDeleteThread
    {
        thread_id: String,
        title: String,
        delete_native: bool,
    },
    ConfirmBatchThreadAction
    {
        action: BatchThreadActionKind,
        scope_label: String,
        thread_ids: Vec<String>,
    },
    ComposerAttachMenu,
    ComposerProjectPicker,
    ComposerWorktreePicker,
    ComposerAgentModelPicker,
    ComposerPermissionPicker,
    SideChatAgentModelPicker,
    SideChatPermissionPicker,
    ThreadScheduleModal,
    ThreadTitleMenu,
    ConfirmDiscardFile
    {
        path: String,
    },
    ConfirmUndoTurnEdits
    {
        thread_id: String,
        turn_id: String,
        file_count: usize,
    },
    BrowserExtensionsMenu,
    BrowserMoreMenu,
    ConfirmClearBrowserData,
    PluginsAddMenu
    {
        anchor_key: String,
    },
    AddMarketplaceModal
    {
        kind: MarketplaceKind,
    },
    MarketplaceInstallMenu
    {
        item: Box<MarketplaceCatalogItemDto>,
        anchor_key: String,
    },
    AddMcpServerModal,
    SkillDetailModal
    {
        skill_path: String,
        skill_name: String,
        description: String,
        scope: SkillScope,
        read_only: bool,
        markdown: String,
    },
    PluginDetailModal
    {
        plugin_id: String,
    },
    McpDetailModal
    {
        agent: AgentKind,
        name: String,
    },
    NewSkillModal,
    ImportSkillModal,
    SkillEditorModal
    {
        skill_path: String,
        skill_name: String,
        read_only: bool,
    },
    ConfirmDeleteSkill
    {
        skill_path: String,
        skill_name: String,
    },
    ConfirmRevokeDevice
    {
        device_id: String,
        device_name: String,
    },
    ConfirmClearBrowserProfile
    {
        scope_id: String,
    },
    ConfirmDeleteProviderProfile
    {
        agent: AgentKind,
        profile_id: String,
        name: String,
    },
    ConfirmRestoreProviderBackup
    {
        agent: AgentKind,
        backup_id: String,
    },
    ConfirmRemoveHost
    {
        host_id: String,
        display_name: String,
    },
    ConfirmDeleteScheduledTask
    {
        task_id: String,
        title: String,
    },
    ConfirmRemoveWorktree
    {
        worktree_id: String,
        branch: String,
        is_dirty: bool,
    },
}
