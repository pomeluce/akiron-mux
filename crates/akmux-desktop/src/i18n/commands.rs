//! Localized display names and descriptions for built-in and workspace slash commands.

use akmux_protocol::{SlashCommandInfo, SlashCommandSource};

use super::Language;

/// Looks up the localized display name for a known built-in or workspace slash command
/// (without leading `/`), e.g. `"compact"` -> `Some("压缩上下文")` in `zh-CN`.
pub fn localized_builtin_command_name(lang: Language, raw_cmd: &str) -> Option<&'static str>
{
    match (lang, raw_cmd.trim().trim_start_matches('/').to_ascii_lowercase().as_str()) {
        (Language::ZhCn, "new") => Some("新建对话"),
        (Language::English, "new") => Some("New chat"),
        (Language::ZhCn, "compact") => Some("压缩上下文"),
        (Language::English, "compact") => Some("Compact context"),
        (Language::ZhCn, "fork") => Some("分叉对话"),
        (Language::English, "fork") => Some("Fork conversation"),
        (Language::ZhCn, "clone") => Some("克隆分支"),
        (Language::English, "clone") => Some("Clone branch"),
        (Language::ZhCn, "plan") => Some("规划模式"),
        (Language::English, "plan") => Some("Plan mode"),
        (Language::ZhCn, "review") => Some("代码审查"),
        (Language::English, "review") => Some("Code review"),
        (Language::ZhCn, "model") => Some("切换模型"),
        (Language::English, "model") => Some("Switch model"),
        (Language::ZhCn, "clear") => Some("清空输入"),
        (Language::English, "clear") => Some("Clear draft"),
        (Language::ZhCn, "thinking") | (Language::ZhCn, "effort") => Some("思考深度"),
        (Language::English, "thinking") | (Language::English, "effort") => Some("Thinking effort"),
        (Language::ZhCn, "name") | (Language::ZhCn, "rename") => Some("重命名会话"),
        (Language::English, "name") | (Language::English, "rename") => Some("Rename session"),
        (Language::ZhCn, "reload") => Some("重载配置"),
        (Language::English, "reload") => Some("Reload extensions"),
        (Language::ZhCn, "grill-me") => Some("深度追问"),
        (Language::English, "grill-me") => Some("Grill me"),
        (Language::ZhCn, "goal") => Some("自主目标"),
        (Language::English, "goal") => Some("Goal loop"),
        (Language::ZhCn, "boost") => Some("深度增强"),
        (Language::English, "boost") => Some("Boost mode"),
        (Language::ZhCn, "learn") => Some("沉淀规则"),
        (Language::English, "learn") => Some("Learn rule"),
        (Language::ZhCn, "files") => Some("打开文件"),
        (Language::English, "files") => Some("Open files"),
        (Language::ZhCn, "diff") => Some("查看变更"),
        (Language::English, "diff") => Some("View changes"),
        (Language::ZhCn, "browser") => Some("打开浏览器"),
        (Language::English, "browser") => Some("Open browser"),
        (Language::ZhCn, "terminal") => Some("打开终端"),
        (Language::English, "terminal") => Some("Open terminal"),
        (Language::ZhCn, "side") => Some("侧边聊天"),
        (Language::English, "side") => Some("Side chat"),
        (Language::ZhCn, "schedule") => Some("定时任务"),
        (Language::English, "schedule") => Some("Schedule task"),
        _ => None,
    }
}

/// Returns localized display name for built-in & workspace slash commands (ChatGPT style:
/// e.g. typing `/compact` matches and shows `/压缩上下文` in `zh-CN`), while preserving
/// user-authored Skill / Extension / PromptTemplate names verbatim.
pub fn slash_command_display_name(lang: Language, cmd: &SlashCommandInfo) -> String
{
    if matches!(cmd.source, SlashCommandSource::Skill | SlashCommandSource::Extension | SlashCommandSource::PromptTemplate) {
        return cmd.name.clone();
    }
    localized_builtin_command_name(lang, &cmd.name).map(ToOwned::to_owned).unwrap_or_else(|| cmd.name.clone())
}

/// Returns localized description for Agent built-in & Workspace slash commands while
/// preserving user-authored Skill / Template descriptions verbatim (`D4`).
pub fn slash_command_description(lang: Language, cmd: &SlashCommandInfo) -> String
{
    if matches!(cmd.source, SlashCommandSource::Skill | SlashCommandSource::Extension | SlashCommandSource::PromptTemplate) {
        return cmd.description.clone();
    }
    let localized = match (lang, cmd.name.to_ascii_lowercase().as_str()) {
        (Language::ZhCn, "new") => Some("开始一个新的空白对话"),
        (Language::English, "new") => Some("Start a fresh conversation"),
        (Language::ZhCn, "compact") => Some("压缩当前对话上下文以节省 Token"),
        (Language::English, "compact") => Some("Summarize conversation context to save tokens"),
        (Language::ZhCn, "fork") => Some("从当前位置分叉出一条新会话"),
        (Language::English, "fork") => Some("Branch conversation from the current point"),
        (Language::ZhCn, "clone") => Some("复制当前活跃会话分支"),
        (Language::English, "clone") => Some("Duplicate current active session branch"),
        (Language::ZhCn, "plan") => Some("先制定分步执行计划再修改代码"),
        (Language::English, "plan") => Some("Create a step-by-step plan before execution"),
        (Language::ZhCn, "review") => Some("对当前未提交改动执行代码审查"),
        (Language::English, "review") => Some("Run code review on current changes"),
        (Language::ZhCn, "model") => Some("切换当前对话使用的模型"),
        (Language::English, "model") => Some("Switch active model"),
        (Language::ZhCn, "clear") => Some("清空当前输入并重置到空白对话"),
        (Language::English, "clear") => Some("Clear draft and reset to a clean chat"),
        (Language::ZhCn, "thinking") | (Language::ZhCn, "effort") => Some("设置思考 / 推理深度等级"),
        (Language::English, "thinking") | (Language::English, "effort") => Some("Set reasoning / thinking effort level"),
        (Language::ZhCn, "name") | (Language::ZhCn, "rename") => Some("为当前会话设置自定义名称"),
        (Language::English, "name") | (Language::English, "rename") => Some("Set display name for this session"),
        (Language::ZhCn, "reload") => Some("重新加载扩展、Skill 与提示词模板"),
        (Language::English, "reload") => Some("Reload extensions, skills, and prompt templates"),
        (Language::ZhCn, "grill-me") => Some("通过多轮交互追问收敛设计决策"),
        (Language::English, "grill-me") => Some("Align on design choices through interactive Q&A"),
        (Language::ZhCn, "goal") => Some("启动长周期自主目标循环直到完成"),
        (Language::English, "goal") => Some("Run a thorough autonomous goal loop"),
        (Language::ZhCn, "boost") => Some("深度思考、多视角规划与严格验证"),
        (Language::English, "boost") => Some("Deep multi-perspective planning and verification"),
        (Language::ZhCn, "learn") => Some("沉淀当前经验为可复用的规则或 Skill"),
        (Language::English, "learn") => Some("Capture a reusable rule or skill"),
        (Language::ZhCn, "files") => Some("打开右侧工作区文件浏览器"),
        (Language::English, "files") => Some("Open Workspace File Explorer panel"),
        (Language::ZhCn, "diff") => Some("打开右侧 Git 改动与审查面板"),
        (Language::English, "diff") => Some("Open Git Diff & Review panel"),
        (Language::ZhCn, "browser") => Some("打开内置浏览器预览页面"),
        (Language::English, "browser") => Some("Open Built-in Browser panel"),
        (Language::ZhCn, "terminal") => Some("在右侧边栏打开交互式终端"),
        (Language::English, "terminal") => Some("Open interactive Terminal tab"),
        (Language::ZhCn, "side") => Some("在右侧边栏开启独立侧边聊天"),
        (Language::English, "side") => Some("Open independent Side Chat tab"),
        (Language::ZhCn, "schedule") => Some("为当前会话绑定或管理定时任务"),
        (Language::English, "schedule") => Some("Attach or manage a Scheduled Task on this thread"),
        _ => None,
    };
    localized.map(ToOwned::to_owned).unwrap_or_else(|| cmd.description.clone())
}
