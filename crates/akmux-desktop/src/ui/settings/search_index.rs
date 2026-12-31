//! ChatGPT-style Global Settings Search Index (`#9`).

use gpui_kit::assets::IconName;

use crate::i18n::{self, Language};
use crate::state::{BrowserSettingsSubpage, PluginsTab, SettingsSection};

pub(super) struct SettingSearchItem
{
    pub section: SettingsSection,
    pub browser_subpage: Option<BrowserSettingsSubpage>,
    pub plugins_tab: Option<PluginsTab>,
    pub icon: IconName,
    pub title_zh: &'static str,
    pub title_en: &'static str,
    pub desc_zh: &'static str,
    pub desc_en: &'static str,
    pub keywords: &'static str,
}

pub(super) const SETTINGS_SEARCH_INDEX: &[SettingSearchItem] = &[
    // General
    SettingSearchItem {
        section: SettingsSection::General,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Languages,
        title_zh: "应用语言",
        title_en: "App Language",
        desc_zh: "切换简体中文或 English 界面语言",
        desc_en: "Switch interface language between Chinese and English",
        keywords: "language locale zh en 语言 国际化 中文 英文",
    },
    SettingSearchItem {
        section: SettingsSection::General,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Settings,
        title_zh: "启动界面",
        title_en: "Startup Screen",
        desc_zh: "启动时打开新聊天或恢复上次打开的会话",
        desc_en: "Open a new chat or restore last opened thread on launch",
        keywords: "startup launch new chat last opened 启动 新聊天 上次",
    },
    SettingSearchItem {
        section: SettingsSection::General,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Bot,
        title_zh: "默认智能体",
        title_en: "Default Agent",
        desc_zh: "新建会话时默认选用的 Agent CLI",
        desc_en: "Default Agent CLI selected for new threads",
        keywords: "default agent codex antigravity pi 默认 智能体",
    },
    SettingSearchItem {
        section: SettingsSection::General,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Shield,
        title_zh: "默认审批权限",
        title_en: "Default Approval Permission",
        desc_zh: "设置新建会话默认的执行与审批权限（默认：自动）",
        desc_en: "Default execution & approval permission mode for new threads (default: Auto)",
        keywords: "approval permission default auto ask plan full access 审批 权限 默认 自动 只读 完全访问",
    },
    SettingSearchItem {
        section: SettingsSection::General,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::PanelLeft,
        title_zh: "关闭窗口行为与托盘",
        title_en: "Window Close Action & Tray",
        desc_zh: "设置关闭窗口时最小化到托盘或直接退出程序",
        desc_en: "Minimize to tray or quit application when closing window",
        keywords: "tray minimize quit close daemon 托盘 关闭 退出 后台",
    },
    SettingSearchItem {
        section: SettingsSection::General,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::MessageSquare,
        title_zh: "编辑器、发送快捷键与上下文显示",
        title_en: "Editor, Send Shortcut & Context Usage",
        desc_zh: "配置上下文用量圆环、发送快捷键、后续消息排队与代码换行",
        desc_en: "Configure context usage ring, Enter shortcut, follow-up queue, and code wrapping",
        keywords: "editor context send shortcut enter followup queue steer wrap activity 编辑器 上下文 发送 快捷键 排队 引导 换行",
    },
    SettingSearchItem {
        section: SettingsSection::General,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::RefreshCw,
        title_zh: "重新扫描原生历史 / 恢复隐藏会话",
        title_en: "Rescan Native History / Restore Hidden",
        desc_zh: "重新索引本地 Codex / Antigravity / Pi 历史记录或恢复已隐藏会话",
        desc_en: "Re-index native CLI histories or restore hidden sessions",
        keywords: "history scan rescan restore hidden 历史 扫描 恢复 隐藏",
    },
    // Archived Chats
    SettingSearchItem {
        section: SettingsSection::ArchivedChats,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Archive,
        title_zh: "已归档的聊天",
        title_en: "Archived Chats",
        desc_zh: "查看所有已归档会话，支持恢复到侧栏或永久删除",
        desc_en: "View all archived conversations, restore to sidebar, or permanently delete",
        keywords: "archive archived chats threads restore unarchive delete 归档 已归档 聊天 会话 恢复 删除",
    },
    // Appearance
    SettingSearchItem {
        section: SettingsSection::Appearance,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Palette,
        title_zh: "颜色模式、主题与强调色",
        title_en: "Color Mode, Theme & Accent",
        desc_zh: "跟随系统 / 浅色 / 深色模式、主题预设、背景与前景色",
        desc_en: "System / Light / Dark mode, theme preset, background, and foreground colors",
        keywords: "theme dark light system preset accent background foreground 颜色 主题 浅色 深色 强调色 背景 前景",
    },
    SettingSearchItem {
        section: SettingsSection::Appearance,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Code,
        title_zh: "代码块高亮主题",
        title_en: "Code Block Highlight Theme",
        desc_zh: "自定义对话与预览中代码块的语法配色方案",
        desc_en: "Choose syntax highlighting theme for conversation code blocks",
        keywords: "code block theme syntax highlight onedark github nord dracula 代码块 主题 高亮",
    },
    SettingSearchItem {
        section: SettingsSection::Appearance,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Type,
        title_zh: "界面字体、代码字体与终端字号",
        title_en: "Interface, Code & Terminal Fonts",
        desc_zh: "调整界面字体、内容字体、代码字体、终端字体与字号大小",
        desc_en: "Configure interface, content, code, terminal font families and sizes",
        keywords: "font size ui code terminal nerd maple noto weight 字体 字号 代码 终端 粗细",
    },
    SettingSearchItem {
        section: SettingsSection::Appearance,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::PanelLeft,
        title_zh: "半透明侧边栏、窗口标题栏样式与对比度",
        title_en: "Translucent Sidebar, Window Titlebar & Contrast",
        desc_zh: "开启半透明毛玻璃侧边栏、切换窗口标题栏样式（系统原生 / 集成标题栏）、对比度滑块与减少动态效果",
        desc_en: "Toggle translucent sidebar, window titlebar style (System Native / Integrated CSD), contrast slider, and reduce motion",
        keywords:
            "translucent blur mica acrylic backdrop sidebar titlebar csd ssd native custom window controls contrast motion streamer pointer spell 半透明 云母 亚克力 材质 侧边栏 标题栏 窗口按钮 装饰 对比度 动画 脱敏",
    },
    // Agents
    SettingSearchItem {
        section: SettingsSection::Agents,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Bot,
        title_zh: "智能体接入管理（Codex / Antigravity / Pi）",
        title_en: "Agent CLI Onboarding (Codex / Antigravity / Pi)",
        desc_zh: "按需启用或停用主机上的 Agent CLI、检测版本与复制登录命令",
        desc_en: "Enable or disable Agent CLIs per host, inspect versions, and copy login commands",
        keywords: "agent codex antigravity agy pi cli enable onboard login 智能体 接入 启用 登录",
    },
    // Notifications
    SettingSearchItem {
        section: SettingsSection::Notifications,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Bell,
        title_zh: "桌面通知与提示音",
        title_en: "Desktop Notifications & Sound",
        desc_zh: "配置轮次完成、权限审批、问题通知、提示音与远程推送桥接",
        desc_en: "Configure completion, approval, question alerts, sounds, and push bridge",
        keywords: "notification alert sound chime push mute 通知 提示音 审批 推送 静音",
    },
    // Keyboard Shortcuts
    SettingSearchItem {
        section: SettingsSection::KeyboardShortcuts,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Keyboard,
        title_zh: "键盘快捷键",
        title_en: "Keyboard Shortcuts",
        desc_zh: "查看与按按键搜索聊天、导航、浏览器与编程快捷键",
        desc_en: "Browse and key-capture shortcuts for chat, navigation, browser, and coding",
        keywords: "keyboard shortcut keybind hotkey 快捷键 键盘 热键",
    },
    // Plugins / Skills / MCP
    SettingSearchItem {
        section: SettingsSection::Plugins,
        browser_subpage: None,
        plugins_tab: Some(PluginsTab::Plugins),
        icon: IconName::Plug,
        title_zh: "插件与在线市场",
        title_en: "Plugins & Online Marketplaces",
        desc_zh: "管理已安装插件、浏览插件市场并按智能体安装",
        desc_en: "Manage installed plugins, browse marketplaces, and install per agent",
        keywords: "plugin marketplace install extension 插件 市场 安装",
    },
    SettingSearchItem {
        section: SettingsSection::Plugins,
        browser_subpage: None,
        plugins_tab: Some(PluginsTab::Skills),
        icon: IconName::Sparkles,
        title_zh: "技能（Skills）管理",
        title_en: "Skills Manager",
        desc_zh: "创建、导入 ZIP/URL、编辑 SKILL.md 并分配全局或单智能体技能",
        desc_en: "Create, import ZIP/URL, edit SKILL.md, and assign skills globally or per agent",
        keywords: "skill skills zip url markdown 技能 创建 导入",
    },
    SettingSearchItem {
        section: SettingsSection::Plugins,
        browser_subpage: None,
        plugins_tab: Some(PluginsTab::Mcp),
        icon: IconName::Server,
        title_zh: "MCP 服务器配置",
        title_en: "MCP Servers",
        desc_zh: "管理 Stdio / HTTP MCP 服务器并从 MCP 市场一键安装",
        desc_en: "Configure Stdio / HTTP MCP servers and install from the MCP registry",
        keywords: "mcp server stdio http tool 服务器 插件",
    },
    // Browser
    SettingSearchItem {
        section: SettingsSection::Browser,
        browser_subpage: Some(BrowserSettingsSubpage::Main),
        plugins_tab: None,
        icon: IconName::Globe,
        title_zh: "内置 Chromium (CEF 158) 引擎与链接策略",
        title_en: "Embedded Chromium (CEF 158) & Links",
        desc_zh: "按需下载/管理内置浏览器运行时、搜索引擎、代理、下载与清理浏览数据",
        desc_en: "Download/manage embedded Chromium runtime, search engine, proxy, downloads, and clear data",
        keywords: "browser chromium cef runtime download proxy search engine history cookies cache 浏览器 引擎 下载 代理 缓存 历史",
    },
    SettingSearchItem {
        section: SettingsSection::Browser,
        browser_subpage: Some(BrowserSettingsSubpage::Extensions),
        plugins_tab: None,
        icon: IconName::Puzzle,
        title_zh: "浏览器扩展程序管理",
        title_en: "Browser Extensions Manager",
        desc_zh: "启用/停用、安装扩展、开发者模式加载/打包未打包扩展",
        desc_en: "Toggle, install Chrome extensions, and use Developer Mode load/pack tools",
        keywords: "browser extension chrome web store crx developer mode 浏览器 扩展 商店 开发者模式",
    },
    SettingSearchItem {
        section: SettingsSection::Browser,
        browser_subpage: Some(BrowserSettingsSubpage::Passwords),
        plugins_tab: None,
        icon: IconName::Lock,
        title_zh: "浏览器密码管理器与自动填充",
        title_en: "Browser Password Manager & Autofill",
        desc_zh: "管理加密保存的网站登录凭据与联系信息",
        desc_en: "Manage encrypted saved website passwords and autofill contact info",
        keywords: "password autofill contact credential 密码 自动填充 联系人 凭据",
    },
    SettingSearchItem {
        section: SettingsSection::Browser,
        browser_subpage: Some(BrowserSettingsSubpage::SitePermissions),
        plugins_tab: None,
        icon: IconName::Shield,
        title_zh: "网站权限与 Agent 浏览器访问策略",
        title_en: "Site Permissions & Agent Browser Policy",
        desc_zh: "设置白名单域名、JS 执行权限及摄像头/麦克风/定位/通知/剪贴板权限",
        desc_en: "Configure origin allowlist, JS eval gate, and camera/mic/location/notification permissions",
        keywords: "site permission camera mic location clipboard allowlist eval 网站 权限 白名单 摄像头 麦克风",
    },
    // Models & Providers
    SettingSearchItem {
        section: SettingsSection::ModelsAndProviders,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::SlidersHorizontal,
        title_zh: "模型供应商管理与密钥保险库",
        title_en: "Models, Providers & Credential Vault",
        desc_zh: "配置官方/第三方供应商 Profile、Codex 自定义模型目录、预览应用与备份恢复",
        desc_en: "Manage official/third-party provider profiles, custom Codex catalogs, vault, and backups",
        keywords: "provider model api key vault backup catalog codex pi antigravity 供应商 模型 密钥 备份 目录",
    },
    // Connections
    SettingSearchItem {
        section: SettingsSection::Connections,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Terminal,
        title_zh: "主机连接（SSH / WSL / E2EE 移动端配对）",
        title_en: "Host Connections (SSH / WSL / E2EE Mobile)",
        desc_zh: "连接远程 SSH 主机、WSL 发行版、扫码端到端配对与撤销已授权设备",
        desc_en: "Connect remote SSH hosts, WSL distros, QR E2EE pairing, and manage authorized devices",
        keywords: "connection host ssh wsl remote e2ee qr pair mobile device 连接 主机 远程 配对 移动端 设备",
    },
    // Code Review
    SettingSearchItem {
        section: SettingsSection::CodeReview,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::Code,
        title_zh: "代码审查与项目规则",
        title_en: "Code Review & Project Rules",
        desc_zh: "启用代码导航、审查语言、全局指南与按项目配置的详细审查规则",
        desc_en: "Configure code navigation, review language, global guidelines, and per-project rules",
        keywords: "code review diff split guidelines project rule 代码 审查 规则 差异",
    },
    // Worktrees
    SettingSearchItem {
        section: SettingsSection::Worktrees,
        browser_subpage: None,
        plugins_tab: None,
        icon: IconName::GitBranch,
        title_zh: "Git Worktree 工作树管理",
        title_en: "Git Worktrees",
        desc_zh: "设置分支前缀、自动清理、初始化钩子并管理托管的隔离工作树",
        desc_en: "Configure branch prefix, auto cleanup, setup hooks, and manage isolated worktrees",
        keywords: "worktree git branch hook cleanup merge handoff 工作树 分支 钩子 清理",
    },
];

pub(super) fn search_settings_items(query: &str) -> Vec<&'static SettingSearchItem>
{
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let tokens: Vec<&str> = q.split_whitespace().collect();
    SETTINGS_SEARCH_INDEX
        .iter()
        .filter(|item| {
            let hay = format!("{} {} {} {} {}", item.title_zh, item.title_en, item.desc_zh, item.desc_en, item.keywords).to_ascii_lowercase();
            tokens.iter().all(|tok| hay.contains(tok))
        })
        .collect()
}

pub(super) fn section_title(lang: Language, sec: SettingsSection) -> &'static str
{
    match sec {
        SettingsSection::General => i18n::text(lang, "settings.general"),
        SettingsSection::ArchivedChats => i18n::text(lang, "settings.archived_chats"),
        SettingsSection::Appearance => i18n::text(lang, "settings.appearance"),
        SettingsSection::Agents => i18n::text(lang, "settings.agents"),
        SettingsSection::Notifications => i18n::text(lang, "settings.notifications"),
        SettingsSection::KeyboardShortcuts => i18n::text(lang, "settings.shortcuts"),
        SettingsSection::Plugins => i18n::text(lang, "settings.plugins"),
        SettingsSection::Browser => i18n::text(lang, "settings.browser"),
        SettingsSection::ModelsAndProviders => i18n::text(lang, "settings.providers"),
        SettingsSection::Connections => i18n::text(lang, "settings.connections"),
        SettingsSection::CodeReview => i18n::text(lang, "settings.code_review"),
        SettingsSection::Worktrees => i18n::text(lang, "settings.worktrees"),
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn settings_search_matches_bilingual_queries_across_sections()
    {
        let perm = search_settings_items("审批权限");
        assert!(perm.iter().any(|it| it.section == SettingsSection::General));
        let arch = search_settings_items("已归档");
        assert!(arch.iter().any(|it| it.section == SettingsSection::ArchivedChats));
        let trans = search_settings_items("translucent");
        assert!(trans.iter().any(|it| it.section == SettingsSection::Appearance));
        let ext = search_settings_items("扩展程序");
        assert!(ext
            .iter()
            .any(|it| it.section == SettingsSection::Browser && it.browser_subpage == Some(BrowserSettingsSubpage::Extensions)));
        assert!(search_settings_items("   ").is_empty());
    }
}
