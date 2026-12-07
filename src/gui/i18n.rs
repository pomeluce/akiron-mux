use akmux_core::adapters::{AuthKind, AuthState};
use akmux_core::core::model::{Language, ProfileMode, SyncState, TargetKind};

pub fn text(language: Language, key: &str) -> &'static str
{
    let english = matches!(language, Language::English);
    match (key, english) {
        ("app.title", false) => "AkironMux",
        ("app.title", true) => "AkironMux",
        ("app.subtitle", false) => "本地模型供应配置管理器",
        ("app.subtitle", true) => "Local model provider manager",
        ("nav.targets", false) => "执行目标",
        ("nav.targets", true) => "Targets",
        ("nav.workspace", false) => "当前目标工作区",
        ("nav.workspace", true) => "Workspace",
        ("nav.overview", false) => "总览",
        ("nav.overview", true) => "Overview",
        ("overview.title", false) => "工具配置总览",
        ("overview.title", true) => "Tools Overview",
        ("nav.refresh", false) => "重新探测",
        ("nav.refresh", true) => "Rediscover",
        ("nav.refreshing", false) => "探测中…",
        ("nav.refreshing", true) => "Discovering…",
        ("nav.settings", false) => "设置",
        ("nav.settings", true) => "Settings",
        ("nav.back", false) => "返回总览",
        ("nav.back", true) => "Back to overview",
        ("target.missing", false) => "已失效",
        ("target.missing", true) => "Missing",
        ("target.needs_attention", false) => "需要修正",
        ("target.needs_attention", true) => "Needs attention",
        ("target.ready", false) => "可用",
        ("target.ready", true) => "Ready",
        ("target.wsl", false) => "WSL",
        ("target.wsl", true) => "WSL",
        ("target.native", false) => "本机",
        ("target.native", true) => "Native",
        ("target.home_label", false) => "HOME 路径",
        ("target.home_label", true) => "HOME path",
        ("tools.title", false) => "工具配置状态",
        ("tools.title", true) => "Tools",
        ("tool.antigravity", false) => "Antigravity",
        ("tool.antigravity", true) => "Antigravity",
        ("tool.codex", false) => "Codex",
        ("tool.codex", true) => "Codex",
        ("tool.claude_code", false) => "Claude Code",
        ("tool.claude_code", true) => "Claude Code",
        ("tool.not_installed", false) => "未安装",
        ("tool.not_installed", true) => "Not installed",
        ("tool.version", false) => "版本",
        ("tool.version", true) => "v",
        ("tool.active_profile", false) => "当前配置",
        ("tool.active_profile", true) => "Active profile",
        ("tool.active_badge", false) => "当前",
        ("tool.active_badge", true) => "Active",
        ("tool.set_active", false) => "设为当前",
        ("tool.set_active", true) => "Activate",
        ("tool.applied_at", false) => "最后应用",
        ("tool.applied_at", true) => "Last applied",
        ("tool.never", false) => "从未应用",
        ("tool.never", true) => "Never applied",
        ("tool.configure", false) => "管理配置",
        ("tool.configure", true) => "Manage",
        ("tool.apply", false) => "应用",
        ("tool.apply", true) => "Apply",
        ("tool.apply_all", false) => "应用全部",
        ("tool.apply_all", true) => "Apply all",
        ("tool.force_apply", false) => "强制覆盖",
        ("tool.force_apply", true) => "Force override",
        ("tool.backups", false) => "备份",
        ("tool.backups", true) => "Backups",
        ("tool.import", false) => "导入",
        ("tool.import", true) => "Import",
        ("tool.check", false) => "检查状态",
        ("tool.check", true) => "Check status",
        ("tool.checking", false) => "检查中…",
        ("tool.checking", true) => "Checking…",
        ("tool.no_profile", false) => "未配置",
        ("tool.no_profile", true) => "Not configured",
        ("tool.auth_label", false) => "认证状态",
        ("tool.auth_label", true) => "Auth state",
        ("auth.official", false) => "官方认证文件就绪",
        ("auth.official", true) => "Official auth ready",
        ("auth.third_party", false) => "第三方 Key 已写入原生文件",
        ("auth.third_party", true) => "Third-party key applied",
        ("auth.missing", false) => "未检测到认证，请进入 CLI 登录",
        ("auth.missing", true) => "No auth — log in via CLI",
        ("auth.unknown", false) => "未知认证文件格式",
        ("auth.unknown", true) => "Unrecognized auth format",
        ("workbench.tab_profiles", false) => "配置编辑",
        ("workbench.tab_profiles", true) => "Profiles",
        ("workbench.tab_preview", false) => "差异预览",
        ("workbench.tab_preview", true) => "Diff preview",
        ("workbench.tab_backups", false) => "备份恢复",
        ("workbench.tab_backups", true) => "Backups",
        ("workbench.tab_import", false) => "从原生导入",
        ("workbench.tab_import", true) => "Import",
        ("mode.official", false) => "官方模式",
        ("mode.official", true) => "Official",
        ("mode.third_party", false) => "第三方模式",
        ("mode.third_party", true) => "Third party",
        ("mode.official_hint", false) => "清除 Akmux 管理的第三方字段，随后请在原生 CLI 中完成官方登录。",
        ("mode.official_hint", true) => "Removes Akmux-managed overrides. Complete official login inside the native CLI.",
        ("editor.title", false) => "配置工作台",
        ("editor.title", true) => "Workbench",
        ("editor.new", false) => "新建配置",
        ("editor.new", true) => "New profile",
        ("editor.profiles", false) => "配置列表",
        ("editor.profiles", true) => "Profiles",
        ("editor.name", false) => "配置名称",
        ("editor.name", true) => "Profile name",
        ("editor.environment", false) => "运行环境",
        ("editor.environment", true) => "Environment",
        ("editor.url", false) => "服务 URL",
        ("editor.url", true) => "Service URL",
        ("editor.key", false) => "API Key",
        ("editor.key", true) => "API key",
        ("editor.key_placeholder", false) => "输入新 Key，留空保留已存 Key",
        ("editor.key_placeholder", true) => "Enter new key or leave blank",
        ("editor.clear_key", false) => "清除已存 Key",
        ("editor.clear_key", true) => "Clear saved key",
        ("editor.wire", false) => "网关协议",
        ("editor.wire", true) => "Wire protocol",
        ("editor.catalog", false) => "自定义 Catalog",
        ("editor.catalog", true) => "Custom Catalog",
        ("editor.catalog_hint", false) => "留空时使用 Codex 原生模型。启用自定义 Catalog 需包含至少一个模型和唯一默认模型。",
        ("editor.catalog_hint", true) => "Leave disabled to use native Codex models. Custom catalogs require at least one model and one default model.",
        ("catalog.enable", false) => "启用自定义 Catalog",
        ("catalog.enable", true) => "Enable custom catalog",
        ("catalog.mode_form", false) => "结构化表单",
        ("catalog.mode_form", true) => "Form",
        ("catalog.mode_json", false) => "JSON 源码",
        ("catalog.mode_json", true) => "Raw JSON",
        ("catalog.add_model", false) => "添加模型",
        ("catalog.add_model", true) => "Add model",
        ("catalog.insert_starter", false) => "插入示例模型",
        ("catalog.insert_starter", true) => "Insert sample",
        ("catalog.remove_model", false) => "移除模型",
        ("catalog.remove_model", true) => "Remove",
        ("catalog.set_default", false) => "设为默认",
        ("catalog.set_default", true) => "Set default",
        ("catalog.default_badge", false) => "默认",
        ("catalog.default_badge", true) => "Default",
        ("catalog.slug", false) => "模型 Slug",
        ("catalog.slug", true) => "Model slug",
        ("catalog.display_name", false) => "显示名称",
        ("catalog.display_name", true) => "Display name",
        ("catalog.description", false) => "模型描述",
        ("catalog.description", true) => "Description",
        ("catalog.context_window", false) => "上下文窗口",
        ("catalog.context_window", true) => "Context window",
        ("catalog.max_context_window", false) => "最大上下文",
        ("catalog.max_context_window", true) => "Max context",
        ("catalog.effective_percent", false) => "有效比例 (%)",
        ("catalog.effective_percent", true) => "Effective %",
        ("catalog.default_reasoning", false) => "默认推理强度",
        ("catalog.default_reasoning", true) => "Default reasoning",
        ("catalog.supported_reasoning", false) => "支持的推理强度",
        ("catalog.supported_reasoning", true) => "Supported reasoning",
        ("catalog.reasoning_descriptions_hint", false) => "各等级说明将按官方标准自动填充；全部取消表示不暴露推理等级选择器。",
        ("catalog.reasoning_descriptions_hint", true) => "Standard descriptions are filled automatically for each level; deselect all if the model exposes no effort picker.",
        ("catalog.truncation_policy", false) => "输出截断策略",
        ("catalog.truncation_policy", true) => "Truncation policy",
        ("catalog.truncation_limit", false) => "截断上限",
        ("catalog.truncation_limit", true) => "Limit",
        ("catalog.common_fields_hint", false) => "其余 Codex 通用协议字段（如 shell_type、visibility、apply_patch_tool_type、base_instructions 等）将在写入时自动按官方标准合并。",
        ("catalog.common_fields_hint", true) => {
            "Shared Codex protocol fields (shell_type, visibility, apply_patch_tool_type, base_instructions, etc.) are merged automatically on apply."
        }
        ("catalog.modalities", false) => "输入模态",
        ("catalog.modalities", true) => "Input modalities",
        ("catalog.parallel_tools", false) => "并行工具调用",
        ("catalog.parallel_tools", true) => "Parallel tool calls",
        ("catalog.search_tool", false) => "支持搜索工具",
        ("catalog.search_tool", true) => "Search tool",
        ("catalog.verbosity", false) => "输出详略控制",
        ("catalog.verbosity", true) => "Verbosity support",
        ("catalog.default_verbosity", false) => "默认详略度",
        ("catalog.default_verbosity", true) => "Default verbosity",
        ("catalog.model_tab", false) => "模型",
        ("catalog.model_tab", true) => "Model",
        ("editor.claude_models", false) => "模型覆盖",
        ("editor.claude_models", true) => "Model overrides",
        ("editor.model", false) => "默认模型",
        ("editor.model", true) => "Default model",
        ("editor.opus", false) => "Opus 模型",
        ("editor.opus", true) => "Opus model",
        ("editor.sonnet", false) => "Sonnet 模型",
        ("editor.sonnet", true) => "Sonnet model",
        ("editor.haiku", false) => "Haiku 模型",
        ("editor.haiku", true) => "Haiku model",
        ("editor.fable", false) => "Fable 模型",
        ("editor.fable", true) => "Fable model",
        ("editor.subagent", false) => "Subagent 模型",
        ("editor.subagent", true) => "Subagent model",
        ("editor.context_1m", false) => "1M 上下文",
        ("editor.context_1m", true) => "1M context",
        ("editor.unsaved_title", false) => "有未保存的配置更改",
        ("editor.unsaved_title", true) => "Unsaved changes",
        ("editor.unsaved_body", false) => "当前配置包含尚未保存的编辑内容。离开将丢失这些更改，是否继续？",
        ("editor.unsaved_body", true) => "You have unsaved changes in this profile. Leaving now will discard them.",
        ("editor.unsaved_keep", false) => "继续编辑",
        ("editor.unsaved_keep", true) => "Keep editing",
        ("editor.unsaved_discard", false) => "放弃更改",
        ("editor.unsaved_discard", true) => "Discard changes",
        ("editor.unsaved_save_leave", false) => "保存草稿并离开",
        ("editor.unsaved_save_leave", true) => "Save draft & leave",
        ("editor.save", false) => "保存草稿",
        ("editor.save", true) => "Save draft",
        ("editor.save_apply", false) => "保存并应用",
        ("editor.save_apply", true) => "Save and apply",
        ("editor.delete", false) => "删除配置",
        ("editor.delete", true) => "Delete profile",
        ("editor.delete_confirm", false) => "再次点击确认删除",
        ("editor.delete_confirm", true) => "Click again to confirm",
        ("editor.key_saved", false) => "Key 已保存",
        ("editor.key_saved", true) => "Key saved",
        ("editor.key_missing", false) => "未保存 Key",
        ("editor.key_missing", true) => "No key saved",
        ("editor.official_key_hint", false) => "官方模式不保存第三方 Key。",
        ("editor.official_key_hint", true) => "Official mode does not store a third-party key.",
        ("editor.preview", false) => "预览差异",
        ("editor.preview", true) => "Preview changes",
        ("editor.preview_needs_save", false) => "请先保存配置，再预览差异。",
        ("editor.preview_needs_save", true) => "Save the profile before previewing changes.",
        ("editor.preview_select_hint", false) => "在左侧选择或保存一个配置后即可查看将写入原生文件的精确差异。",
        ("editor.preview_select_hint", true) => "Select or save a profile to preview exact changes to native files.",
        ("editor.corrupt_recovery_hint", false) => "检测到原生配置文件无法解析，Akmux 禁止强制覆盖，请前往备份恢复或手动修复文件。",
        ("editor.corrupt_recovery_hint", true) => "Native file cannot be parsed. Force override is disabled; restore from backup or repair the file manually.",
        ("editor.open_backups", false) => "前往备份恢复",
        ("editor.open_backups", true) => "Open backups",
        ("editor.preview_files", false) => "将修改的文件",
        ("editor.preview_files", true) => "Files to change",
        ("editor.preview_changes", false) => "受管字段变化",
        ("editor.preview_changes", true) => "Managed field changes",
        ("editor.preview_secrets", false) => "秘密状态",
        ("editor.preview_secrets", true) => "Secret presence",
        ("editor.preview_write", false) => "写入",
        ("editor.preview_write", true) => "write",
        ("editor.preview_remove", false) => "删除",
        ("editor.preview_remove", true) => "remove",
        ("editor.preview_present", false) => "存在",
        ("editor.preview_present", true) => "present",
        ("editor.preview_absent", false) => "不存在",
        ("editor.preview_absent", true) => "absent",
        ("editor.preview_none", false) => "没有需要变更的文件或受管字段。",
        ("editor.preview_none", true) => "No files or managed fields would change.",
        ("backups.title", false) => "集中式备份",
        ("backups.title", true) => "Central backups",
        ("backups.empty", false) => "当前目标与工具还没有备份。",
        ("backups.empty", true) => "No backups for this target and tool yet.",
        ("backups.contains_secrets", false) => "含秘密（加密）",
        ("backups.contains_secrets", true) => "Contains secrets (encrypted)",
        ("backups.plain", false) => "不含秘密",
        ("backups.plain", true) => "No secrets",
        ("backups.locked", false) => "已锁定",
        ("backups.locked", true) => "Locked",
        ("backups.lock", false) => "锁定",
        ("backups.lock", true) => "Lock",
        ("backups.unlock", false) => "解锁",
        ("backups.unlock", true) => "Unlock",
        ("backups.restore", false) => "恢复",
        ("backups.restore", true) => "Restore",
        ("backups.restore_confirm", false) => "恢复会先备份当前状态，然后覆盖所选文件。确认恢复？",
        ("backups.restore_confirm", true) => "Restore backs up the current state before overwriting files. Continue?",
        ("backups.confirm", false) => "确认恢复",
        ("backups.confirm", true) => "Confirm restore",
        ("backups.cancel", false) => "取消",
        ("backups.cancel", true) => "Cancel",
        ("backups.reason_apply", false) => "应用前备份",
        ("backups.reason_apply", true) => "Before apply",
        ("backups.reason_restore", false) => "恢复前备份",
        ("backups.reason_restore", true) => "Before restore",
        ("backups.restored", false) => "已恢复快照；请检查状态并按需重新应用当前配置。",
        ("backups.restored", true) => "Snapshot restored. Check status and re-apply the active profile if needed.",
        ("import.title", false) => "从原生导入",
        ("import.title", true) => "Import from native",
        ("import.hint", false) => "导入只创建新的 Akmux 配置，不修改原生文件。",
        ("import.hint", true) => "Import only creates a new Akmux profile; native files are not modified.",
        ("import.name", false) => "新配置名称",
        ("import.name", true) => "New profile name",
        ("import.mode", false) => "识别模式",
        ("import.mode", true) => "Detected mode",
        ("import.secret", false) => "同时导入 Key 到系统凭据存储",
        ("import.secret", true) => "Import the key into the system credential store",
        ("import.confirm", false) => "导入为新配置",
        ("import.confirm", true) => "Import as profile",
        ("import.failed", false) => "无法从当前原生文件生成导入预览。",
        ("import.failed", true) => "Could not build an import preview from the native files.",
        ("import.field.base_url", false) => "Base URL",
        ("import.field.base_url", true) => "Base URL",
        ("import.field.wire_protocol", false) => "网关协议",
        ("import.field.wire_protocol", true) => "Wire protocol",
        ("import.field.api_key", false) => "API Key",
        ("import.field.api_key", true) => "API Key",
        ("import.field.auth", false) => "认证状态",
        ("import.field.auth", true) => "Auth status",
        ("import.field.auth_token", false) => "认证 Token",
        ("import.field.auth_token", true) => "Auth token",
        ("import.field.catalog", false) => "自定义模型目录",
        ("import.field.catalog", true) => "Custom catalog",
        ("import.value.present", false) => "已存在",
        ("import.value.present", true) => "present",
        ("import.value.absent", false) => "不存在",
        ("import.value.absent", true) => "absent",
        ("settings.title", false) => "设置",
        ("settings.title", true) => "Settings",
        ("settings.appearance", false) => "外观与交互",
        ("settings.appearance", true) => "Appearance",
        ("settings.theme", false) => "主题模式",
        ("settings.theme", true) => "Theme",
        ("theme.system", false) => "跟随系统",
        ("theme.system", true) => "System",
        ("theme.light", false) => "亮色",
        ("theme.light", true) => "Light",
        ("theme.dark", false) => "暗色",
        ("theme.dark", true) => "Dark",
        ("settings.linux_titlebar", false) => "窗口标题栏",
        ("settings.linux_titlebar", true) => "Window titlebar",
        ("linux_titlebar.embedded", false) => "一体化 (GTK)",
        ("linux_titlebar.embedded", true) => "Integrated (GTK)",
        ("linux_titlebar.system", false) => "系统原生",
        ("linux_titlebar.system", true) => "System",
        ("settings.language", false) => "界面语言",
        ("settings.language", true) => "Language",
        ("settings.reduce_transparency", false) => "减少透明度",
        ("settings.reduce_transparency", true) => "Reduce transparency",
        ("settings.reduce_motion", false) => "减少动画",
        ("settings.reduce_motion", true) => "Reduce motion",
        ("settings.security", false) => "凭据与诊断",
        ("settings.security", true) => "Credentials & Diagnostics",
        ("settings.credentials", false) => "系统凭据存储",
        ("settings.credentials", true) => "Credential storage",
        ("settings.probe", false) => "检查凭据存储",
        ("settings.probe", true) => "Check credential storage",
        ("settings.diagnostics", false) => "导出诊断",
        ("settings.diagnostics", true) => "Export diagnostics",
        ("settings.about", false) => "关于",
        ("settings.about", true) => "About",
        ("settings.config_path", false) => "主配置路径",
        ("settings.config_path", true) => "Config path",
        ("settings.privacy", false) => "纯本地运行 · 无后台服务 · 无遥测 · 无云请求",
        ("settings.privacy", true) => "Local-only · No background service, telemetry, or cloud requests",
        ("status.never_applied", false) => "未应用",
        ("status.never_applied", true) => "Not applied",
        ("status.in_sync", false) => "已同步",
        ("status.in_sync", true) => "In sync",
        ("status.out_of_sync", false) => "待应用",
        ("status.out_of_sync", true) => "Out of sync",
        ("status.external_conflict", false) => "外部受管变更",
        ("status.external_conflict", true) => "External managed change",
        ("status.external_unmanaged", false) => "外部非受管变更",
        ("status.external_unmanaged", true) => "External unmanaged change",
        ("status.native_missing", false) => "原生文件缺失",
        ("status.native_missing", true) => "Native file missing",
        ("status.corrupt", false) => "文件无法解析",
        ("status.corrupt", true) => "Unparsable file",
        ("status.unsupported", false) => "不支持",
        ("status.unsupported", true) => "Unsupported",
        ("status.not_installed", false) => "CLI 未安装",
        ("status.not_installed", true) => "CLI not installed",
        ("status.needs_attention", false) => "需要检查",
        ("status.needs_attention", true) => "Needs attention",
        ("status.loading", false) => "正在检查状态…",
        ("status.loading", true) => "Checking status…",
        ("status.loading_wsl", false) => "正在连接 WSL 并加载配置状态…",
        ("status.loading_wsl", true) => "Connecting to WSL and loading status…",
        ("status.loading_preview", false) => "正在加载差异预览…",
        ("status.loading_preview", true) => "Loading diff preview…",
        ("status.loading_import", false) => "正在读取原生配置…",
        ("status.loading_import", true) => "Reading native configuration…",
        ("common.dismiss", false) => "关闭",
        ("common.dismiss", true) => "Dismiss",
        ("common.cancel", false) => "取消",
        ("common.cancel", true) => "Cancel",
        ("message.saved", false) => "配置已保存。",
        ("message.saved", true) => "Profile saved.",
        ("message.deleted", false) => "配置已删除。",
        ("message.deleted", true) => "Profile deleted.",
        ("message.activated", false) => "已设为当前配置并应用。",
        ("message.activated", true) => "Set as active profile and applied.",
        ("message.activated_apply_failed", false) => "已设为当前配置，但应用失败：",
        ("message.activated_apply_failed", true) => "Set as active profile, but apply failed: ",
        ("message.key_cleared", false) => "已从系统凭据存储清除 Key。",
        ("message.key_cleared", true) => "Key removed from the system credential store.",
        ("message.applied", false) => "配置已应用。",
        ("message.applied", true) => "Profile applied.",
        ("message.applied_all", false) => "目标上的活动配置已逐项应用。",
        ("message.applied_all", true) => "Active profiles for this target were applied tool by tool.",
        ("message.applied_all_errors", false) => "部分工具应用失败：",
        ("message.applied_all_errors", true) => "Some tools could not be applied: ",
        ("message.refreshed", false) => "目标和 CLI 状态已刷新。",
        ("message.refreshed", true) => "Targets and CLI status refreshed.",
        ("message.credentials_ok", false) => "系统凭据存储可用。",
        ("message.credentials_ok", true) => "System credential storage is available.",
        ("message.diagnostics", false) => "诊断已导出：",
        ("message.diagnostics", true) => "Diagnostics exported: ",
        ("message.imported", false) => "配置已导入。",
        ("message.imported", true) => "Profile imported.",
        ("error.io", false) => "文件读写失败",
        ("error.io", true) => "File I/O failed",
        ("error.parse", false) => "文件解析失败",
        ("error.parse", true) => "File parsing failed",
        ("error.unsupported", false) => "当前目标不支持该操作",
        ("error.unsupported", true) => "This operation is not supported for the target",
        ("error.config_version", false) => "配置版本过新",
        ("error.config_version", true) => "Config schema is too new",
        ("error.invalid_config", false) => "配置无效",
        ("error.invalid_config", true) => "Invalid configuration",
        ("error.credential_store_unavailable", false) => "系统凭据存储不可用",
        ("error.credential_store_unavailable", true) => "System credential storage is unavailable",
        ("error.credential", false) => "凭据操作失败",
        ("error.credential", true) => "Credential operation failed",
        ("error.missing_credential", false) => "缺少 Key",
        ("error.missing_credential", true) => "Missing key",
        ("error.command", false) => "CLI 命令失败",
        ("error.command", true) => "CLI command failed",
        ("error.command_timeout", false) => "CLI 命令超时",
        ("error.command_timeout", true) => "CLI command timed out",
        ("error.external_conflict", false) => "检测到外部受管变更",
        ("error.external_conflict", true) => "External managed-field change detected",
        ("error.corrupt_native_file", false) => "原生文件无法解析，已拒绝覆盖",
        ("error.corrupt_native_file", true) => "Native file is unparsable; refusing to overwrite",
        ("error.verification", false) => "应用后验证失败",
        ("error.verification", true) => "Post-apply verification failed",
        ("error.target_not_found", false) => "找不到目标",
        ("error.target_not_found", true) => "Target not found",
        ("error.profile_not_found", false) => "找不到配置",
        ("error.profile_not_found", true) => "Profile not found",
        ("error.toml_compatibility", false) => "TOML 结构冲突，已拒绝覆盖",
        ("error.toml_compatibility", true) => "TOML structure conflict; refusing to overwrite",
        ("error.backup", false) => "备份操作失败",
        ("error.backup", true) => "Backup operation failed",
        ("error.backup_not_found", false) => "找不到备份",
        ("error.backup_not_found", true) => "Backup not found",
        ("error.backup_mismatch", false) => "备份与目标或工具不匹配",
        ("error.backup_mismatch", true) => "Backup does not match target or tool",
        ("error.secret_backup_unavailable", false) => "无法安全创建含秘密的备份",
        ("error.secret_backup_unavailable", true) => "Cannot safely create a secret-bearing backup",
        ("error.rolled_back", false) => "操作失败，已回滚",
        ("error.rolled_back", true) => "Operation failed and was rolled back",
        ("error.rollback_failed", false) => "操作失败且回滚失败，请立即检查原生文件",
        ("error.rollback_failed", true) => "Operation and rollback failed; inspect native files immediately",
        ("error.externally_managed", false) => "文件由其他工具管理，已拒绝修改",
        ("error.externally_managed", true) => "File is managed by another tool; refusing to modify",
        ("error.other", false) => "操作失败",
        ("error.other", true) => "Operation failed",
        (_, false) => "未知状态",
        (_, true) => "Unknown state",
    }
}

pub fn localized_error(language: Language, error: &akmux_core::core::Error) -> String
{
    let prefix = text(language, &format!("error.{}", error.category()));
    let sep = if matches!(language, Language::ZhCn) { "：" } else { ": " };
    format!("{prefix}{sep}{error}")
}

pub fn localize_import_field_label(language: Language, key: &str) -> String
{
    let lookup = format!("import.field.{key}");
    let translated = text(language, &lookup);
    if translated == text(language, "__missing__") {
        key.to_owned()
    } else {
        translated.to_owned()
    }
}

pub fn localize_import_field_value(language: Language, value: &str) -> String
{
    match value {
        "present" => text(language, "import.value.present").to_owned(),
        "absent" => text(language, "import.value.absent").to_owned(),
        "official" => text(language, "auth.official").to_owned(),
        "third_party" => text(language, "auth.third_party").to_owned(),
        "missing" => text(language, "auth.missing").to_owned(),
        "unknown" => text(language, "auth.unknown").to_owned(),
        other => other.to_owned(),
    }
}

pub fn language_name(language: Language) -> &'static str
{
    match language {
        Language::ZhCn => "中文",
        Language::English => "English",
    }
}

pub fn mode_name(language: Language, mode: ProfileMode) -> &'static str
{
    match mode {
        ProfileMode::Official => text(language, "mode.official"),
        ProfileMode::ThirdParty => text(language, "mode.third_party"),
    }
}

pub fn sync_text(language: Language, sync: &SyncState) -> &'static str
{
    text(language, &sync.label_key().replace("sync.", "status."))
}

pub fn auth_text(language: Language, auth: Option<&AuthState>) -> &'static str
{
    match auth.map(|item| item.kind) {
        Some(AuthKind::Official) => text(language, "auth.official"),
        Some(AuthKind::AkmuxThirdParty) => text(language, "auth.third_party"),
        Some(AuthKind::Unknown) => text(language, "auth.unknown"),
        Some(AuthKind::Missing) | None => text(language, "auth.missing"),
    }
}

pub fn target_display_name(language: Language, target: &akmux_core::core::model::Target) -> String
{
    if target.kind == TargetKind::Native && matches!(language, Language::English) {
        return match target.os.as_deref() {
            Some("macos") => "macOS Native".to_owned(),
            Some("windows") => "Windows Native".to_owned(),
            Some("linux") => "Linux Native".to_owned(),
            Some(other) => format!("{other} Native"),
            None => target.display_name.clone(),
        };
    }
    target.display_name.clone()
}

pub fn format_timestamp(raw: &str) -> String
{
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()
    } else {
        raw.to_owned()
    }
}

pub fn localize_backup_reason(language: Language, reason: &str) -> String
{
    match reason {
        "apply" => text(language, "backups.reason_apply").to_owned(),
        "restore" => text(language, "backups.reason_restore").to_owned(),
        other => other.to_owned(),
    }
}

pub fn localize_runtime_text(language: Language, raw: &str) -> String
{
    if matches!(language, Language::English) {
        return raw.to_owned();
    }

    match raw {
        // Codex adapter warnings
        "The official Codex auth.json was backed up before the third-party key was applied." => "应用第三方 Key 前，已自动备份 Codex 官方 auth.json。".to_owned(),
        "The existing auth.json was not recognized and has been backed up before being replaced." => "原有 auth.json 格式未识别，替换前已自动备份。".to_owned(),
        "The official Codex auth.json saved in a previous backup was restored." => "已从之前的备份恢复 Codex 官方 auth.json。".to_owned(),
        "The Akmux third-party key was removed from auth.json. Run `codex login` for official access." => {
            "已从 auth.json 移除 Akmux 第三方 Key；如需使用官方访问，请运行 `codex login`。".to_owned()
        }

        // Service & apply status/warning messages
        "not checked" => "尚未检查".to_owned(),
        "absent" => "不存在".to_owned(),
        "target is not ready" => "目标环境尚未就绪".to_owned(),
        "run target refresh to detect this CLI" => "请重新探测目标环境以检测此 CLI".to_owned(),
        "CLI version is too old" => "CLI 版本过低".to_owned(),
        "the Windows-native agy CLI does not support gateways"
        | "The Windows-native agy CLI does not support enterprise gateways."
        | "The Windows-native agy CLI is not documented as supporting enterprise gateways." => "Windows 原生 agy CLI 不支持企业网关模式。".to_owned(),
        "This third-party profile has no key in credential storage." => "此第三方配置尚未在凭据存储中保存 Key。".to_owned(),
        "No key is saved for this profile; the preview uses a placeholder key." => "此配置尚未保存 Key，预览使用占位符模拟。".to_owned(),
        "a native file written by Akmux is now missing" => "Akmux 写入的原生配置文件已缺失".to_owned(),
        "fields managed by Akmux were changed outside the app" => "受 Akmux 管理的字段在应用外被修改".to_owned(),
        "the active profile differs from the last applied profile" => "当前活动配置与上次应用的配置不一致".to_owned(),
        "the active profile settings or key changed since the last apply" => "当前活动配置的设置或 Key 在上次应用后已变更".to_owned(),
        "unmanaged fields changed outside the app; they will be preserved" => "非受管字段在应用外被修改，应用时将保留这些改动".to_owned(),

        // Discovery warnings & reasons
        "This WSL distribution was reinstalled." => "此 WSL 发行版已重新安装。".to_owned(),
        "The WSL distribution is not registered." => "该 WSL 发行版未注册。".to_owned(),
        "The default WSL user could not be resolved." => "无法解析 WSL 默认用户。".to_owned(),
        "The WSL HOME directory could not be resolved." => "无法解析 WSL HOME 目录。".to_owned(),
        "The CLI version could not be parsed; check the installation." => "无法解析 CLI 版本，请检查安装状态。".to_owned(),
        "agy CLI was not found" => "未检测到 agy CLI".to_owned(),
        "The agy CLI version could not be parsed; gateway capability is unknown." => "无法解析 agy CLI 版本，网关支持状态未知。".to_owned(),
        "Antigravity ACP settings exist; IDE integrations may require separate gateway configuration." => "检测到 Antigravity ACP 配置，IDE 集成可能需要单独配置网关。".to_owned(),

        // Import preview warnings
        "The Windows-native agy CLI may not support this gateway." => "Windows 原生 agy CLI 可能不支持此网关配置。".to_owned(),
        "No gateway API key was found in the native settings." => "原生配置中未找到网关 API Key。".to_owned(),
        "A model_catalog_json reference exists, but the generated Catalog file could not be imported." => {
            "检测到 model_catalog_json 引用，但未能导入对应的 Catalog 文件。".to_owned()
        }
        "No third-party API key was found in auth.json." => "auth.json 中未找到第三方 API Key。".to_owned(),
        "auth.json is not a recognized Codex credential format." => "auth.json 不是已识别的 Codex 凭据格式。".to_owned(),
        "No third-party auth token was found in settings.json." => "settings.json 中未找到第三方认证 Token。".to_owned(),
        "WSL paths are imported from the selected distribution." => "WSL 路径已从所选发行版导入。".to_owned(),

        _ => localize_templated_runtime_text(raw),
    }
}

fn localize_templated_runtime_text(raw: &str) -> String
{
    if let Some(rest) = raw.strip_prefix("Credential storage could not be read: ") {
        return format!("无法读取系统凭据存储：{rest}");
    }
    if let Some(rest) = raw.strip_prefix("agy CLI is older than the required version ") {
        return format!("agy CLI 版本低于最低要求 {rest}");
    }
    if let Some(rest) = raw.strip_prefix("Both ") {
        if let Some((paths_part, managed_part)) = rest.split_once(" exist; managing ") {
            if let Some((first, second)) = paths_part.split_once(" and ") {
                let managed = managed_part.trim_end_matches('.');
                return format!("同时存在 {first} 和 {second}，当前正在管理 {managed}。");
            }
        }
    }
    if let Some(name) = raw.strip_suffix(" administrator settings can override user gateway settings") {
        return format!("{name} 的管理员策略配置可能会覆盖用户级网关设置。");
    }
    if let Some(path) = raw.strip_suffix(" has administrator gateway settings that take precedence over user settings") {
        return format!("{path} 存在管理员网关策略，优先级高于用户级设置。");
    }
    if let Some(rest) = raw.strip_prefix("Environment variable ") {
        if let Some(var) = rest.strip_suffix(" overrides the user settings file.") {
            return format!("环境变量 {var} 正在覆盖用户配置文件。");
        }
    }
    if let Some(err) = raw.strip_prefix("WSL discovery failed: ") {
        return format!("WSL 环境探测失败：{err}");
    }
    if let Some(err) = raw.strip_prefix("WSL discovery returned an error: ") {
        return format!("WSL 环境探测返回错误：{err}");
    }
    raw.to_owned()
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn localizes_codex_backup_warning_and_keeps_english()
    {
        let raw = "The official Codex auth.json was backed up before the third-party key was applied.";
        let zh = localize_runtime_text(Language::ZhCn, raw);
        assert_ne!(zh, raw);
        assert!(zh.contains("auth.json"));
        assert_eq!(localize_runtime_text(Language::English, raw), raw);
    }

    #[test]
    fn localizes_templated_antigravity_and_credential_warnings()
    {
        let dual = "Both ~/.antigravity/settings.json and ~/.gemini/config/config.json exist; managing ~/.antigravity/settings.json.";
        let zh_dual = localize_runtime_text(Language::ZhCn, dual);
        assert!(zh_dual.contains("同时存在 ~/.antigravity/settings.json 和 ~/.gemini/config/config.json"));

        let env_warn = "Environment variable AGY_LLM_GATEWAY_URL overrides the user settings file.";
        assert_eq!(localize_runtime_text(Language::ZhCn, env_warn), "环境变量 AGY_LLM_GATEWAY_URL 正在覆盖用户配置文件。");

        let cred_warn = "Credential storage could not be read: locked";
        assert_eq!(localize_runtime_text(Language::ZhCn, cred_warn), "无法读取系统凭据存储：locked");

        let win_agy = "The Windows-native agy CLI is not documented as supporting enterprise gateways.";
        assert_ne!(localize_runtime_text(Language::ZhCn, win_agy), win_agy);
    }

    #[test]
    fn localized_error_uses_language_appropriate_separator()
    {
        let err = akmux_core::core::Error::invalid("bad value");
        assert!(localized_error(Language::English, &err).contains(": "));
        assert!(localized_error(Language::ZhCn, &err).contains("："));
    }

    #[test]
    fn all_i18n_keys_exist_in_both_languages()
    {
        const KEYS: &[&str] = &[
            "app.title",
            "app.subtitle",
            "nav.targets",
            "nav.workspace",
            "nav.overview",
            "overview.title",
            "nav.refresh",
            "nav.refreshing",
            "nav.settings",
            "nav.back",
            "target.missing",
            "target.needs_attention",
            "target.ready",
            "target.wsl",
            "target.native",
            "target.home_label",
            "tools.title",
            "tool.antigravity",
            "tool.codex",
            "tool.claude_code",
            "tool.not_installed",
            "tool.version",
            "tool.active_profile",
            "tool.active_badge",
            "tool.set_active",
            "tool.applied_at",
            "tool.never",
            "tool.configure",
            "tool.apply",
            "tool.apply_all",
            "tool.force_apply",
            "tool.backups",
            "tool.import",
            "tool.check",
            "tool.checking",
            "tool.no_profile",
            "tool.auth_label",
            "auth.official",
            "auth.third_party",
            "auth.missing",
            "auth.unknown",
            "workbench.tab_profiles",
            "workbench.tab_preview",
            "workbench.tab_backups",
            "workbench.tab_import",
            "mode.official",
            "mode.third_party",
            "mode.official_hint",
            "editor.title",
            "editor.new",
            "editor.profiles",
            "editor.name",
            "editor.environment",
            "editor.url",
            "editor.key",
            "editor.key_placeholder",
            "editor.clear_key",
            "editor.wire",
            "editor.catalog",
            "editor.catalog_hint",
            "catalog.enable",
            "catalog.mode_form",
            "catalog.mode_json",
            "catalog.add_model",
            "catalog.insert_starter",
            "catalog.remove_model",
            "catalog.set_default",
            "catalog.default_badge",
            "catalog.slug",
            "catalog.display_name",
            "catalog.description",
            "catalog.context_window",
            "catalog.max_context_window",
            "catalog.effective_percent",
            "catalog.default_reasoning",
            "catalog.supported_reasoning",
            "catalog.reasoning_descriptions_hint",
            "catalog.truncation_policy",
            "catalog.truncation_limit",
            "catalog.common_fields_hint",
            "catalog.modalities",
            "catalog.parallel_tools",
            "catalog.search_tool",
            "catalog.verbosity",
            "catalog.default_verbosity",
            "catalog.model_tab",
            "editor.claude_models",
            "editor.model",
            "editor.opus",
            "editor.sonnet",
            "editor.haiku",
            "editor.fable",
            "editor.subagent",
            "editor.context_1m",
            "editor.unsaved_title",
            "editor.unsaved_body",
            "editor.unsaved_keep",
            "editor.unsaved_discard",
            "editor.unsaved_save_leave",
            "editor.save",
            "editor.save_apply",
            "editor.delete",
            "editor.delete_confirm",
            "editor.key_saved",
            "editor.key_missing",
            "editor.official_key_hint",
            "editor.preview",
            "editor.preview_needs_save",
            "editor.preview_select_hint",
            "editor.corrupt_recovery_hint",
            "editor.open_backups",
            "editor.preview_files",
            "editor.preview_changes",
            "editor.preview_secrets",
            "editor.preview_write",
            "editor.preview_remove",
            "editor.preview_present",
            "editor.preview_absent",
            "editor.preview_none",
            "backups.title",
            "backups.empty",
            "backups.contains_secrets",
            "backups.plain",
            "backups.locked",
            "backups.lock",
            "backups.unlock",
            "backups.restore",
            "backups.restore_confirm",
            "backups.confirm",
            "backups.cancel",
            "backups.reason_apply",
            "backups.reason_restore",
            "backups.restored",
            "import.title",
            "import.hint",
            "import.name",
            "import.mode",
            "import.secret",
            "import.confirm",
            "import.failed",
            "import.field.base_url",
            "import.field.wire_protocol",
            "import.field.api_key",
            "import.field.auth",
            "import.field.auth_token",
            "import.field.catalog",
            "import.value.present",
            "import.value.absent",
            "settings.title",
            "settings.appearance",
            "settings.theme",
            "theme.system",
            "theme.light",
            "theme.dark",
            "settings.linux_titlebar",
            "linux_titlebar.embedded",
            "linux_titlebar.system",
            "settings.language",
            "settings.reduce_transparency",
            "settings.reduce_motion",
            "settings.security",
            "settings.credentials",
            "settings.probe",
            "settings.diagnostics",
            "settings.about",
            "settings.config_path",
            "settings.privacy",
            "status.never_applied",
            "status.in_sync",
            "status.out_of_sync",
            "status.external_conflict",
            "status.external_unmanaged",
            "status.native_missing",
            "status.corrupt",
            "status.unsupported",
            "status.not_installed",
            "status.needs_attention",
            "status.loading",
            "status.loading_wsl",
            "status.loading_preview",
            "status.loading_import",
            "common.dismiss",
            "common.cancel",
            "message.saved",
            "message.deleted",
            "message.activated",
            "message.activated_apply_failed",
            "message.key_cleared",
            "message.applied",
            "message.applied_all",
            "message.applied_all_errors",
            "message.refreshed",
            "message.credentials_ok",
            "message.diagnostics",
            "message.imported",
            "error.io",
            "error.parse",
            "error.unsupported",
            "error.config_version",
            "error.invalid_config",
            "error.credential_store_unavailable",
            "error.credential",
            "error.missing_credential",
            "error.command",
            "error.command_timeout",
            "error.external_conflict",
            "error.corrupt_native_file",
            "error.verification",
            "error.target_not_found",
            "error.profile_not_found",
            "error.toml_compatibility",
            "error.backup",
            "error.backup_not_found",
            "error.backup_mismatch",
            "error.secret_backup_unavailable",
            "error.rolled_back",
            "error.rollback_failed",
            "error.externally_managed",
            "error.other",
        ];

        for &key in KEYS {
            let zh = text(Language::ZhCn, key);
            let en = text(Language::English, key);
            assert!(!zh.is_empty(), "ZhCn translation empty for key {key}");
            assert!(!en.is_empty(), "English translation empty for key {key}");
            assert_ne!(zh, "未知状态", "Missing ZhCn translation for key {key}");
            assert_ne!(en, "Unknown state", "Missing English translation for key {key}");
        }
    }
}
