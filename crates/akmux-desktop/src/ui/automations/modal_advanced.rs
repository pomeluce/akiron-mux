//! Create / Edit Scheduled Task Modal — flat horizontal Advanced Options section with floating dropdown triggers (`#1`, `#6`, `#8`).

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_schedule_advanced_section(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let d = &self.schedule_ui.draft;
        let adv_open = d.advanced_open;
        let new_chat = d.new_chat_each_run;
        let ws_insp = d.workspace_inspection_enabled;
        let browser_mcp = d.enable_browser_mcp;
        let use_wt = d.use_isolated_worktree;
        let has_target_proj = d.target_project_id.is_some();

        div()
            .pt_1()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.setting_divider(p))
            .child(
                div()
                    .id("btn-sched-toggle-adv")
                    .py_1()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.schedule_ui.draft.advanced_open = !this.schedule_ui.draft.advanced_open;
                        this.schedule_ui.draft.open_picker = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_primary))
                            .child(i18n::pick(lang, "高级选项", "Advanced Options")),
                    )
                    .child(lucide(if adv_open { IconName::ChevronDown } else { IconName::ChevronRight }, 14., p.text_secondary)),
            )
            .when(adv_open, |sec| {
                sec.child(self.schedule_option_row(i18n::pick(lang, "通知", "Notifications"), None, self.render_schedule_select_trigger("notify", p, cx), p))
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(
                        i18n::pick(lang, "每次开启时运行新聊天", "Start a new chat each run"),
                        Some(i18n::pick(
                            lang,
                            "关闭后可将每次定时输出持续追加到指定已有会话",
                            "Turn off to append outputs to an existing thread",
                        )),
                        self.toggle_btn(
                            "tg-sched-new-chat",
                            new_chat,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.schedule_ui.draft.new_chat_each_run = !this.schedule_ui.draft.new_chat_each_run;
                                this.schedule_ui.draft.open_picker = None;
                                if !this.schedule_ui.draft.new_chat_each_run && this.schedule_ui.draft.bound_thread_id.is_none() {
                                    this.schedule_ui.draft.bound_thread_id = this
                                        .state
                                        .active_thread
                                        .as_ref()
                                        .filter(|t| !t.summary.archived && this.state.enabled_agents.contains(&t.summary.agent))
                                        .map(|t| t.summary.id.clone())
                                        .or_else(|| {
                                            this.state
                                                .threads
                                                .iter()
                                                .find(|t| !t.archived && this.state.enabled_agents.contains(&t.agent))
                                                .map(|t| t.id.clone())
                                        });
                                }
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .when(new_chat, |el| {
                        el.child(self.setting_divider(p))
                            .child(self.schedule_option_row(
                                i18n::pick(lang, "新会话归属分区 / 项目", "Target Space / Project"),
                                None,
                                self.render_schedule_select_trigger("target_space", p, cx),
                                p,
                            ))
                            .when(has_target_proj, |el2| {
                                el2.child(self.setting_divider(p)).child(self.schedule_option_row(
                                    i18n::pick(lang, "使用隔离 Git Worktree", "Run in isolated Git Worktree"),
                                    Some(i18n::pick(lang, "避免定时任务改动污染当前工作目录", "Isolate edits from main working tree")),
                                    self.toggle_btn(
                                        "tg-sched-wt",
                                        use_wt,
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            this.schedule_ui.draft.use_isolated_worktree = !this.schedule_ui.draft.use_isolated_worktree;
                                            cx.notify();
                                        }),
                                    ),
                                    p,
                                ))
                            })
                    })
                    .when(!new_chat, |el| {
                        el.child(self.setting_divider(p))
                            .child(self.schedule_option_row(
                                i18n::pick(lang, "关联目标会话", "Bound Target Thread"),
                                None,
                                self.render_schedule_select_trigger("bound_thread", p, cx),
                                p,
                            ))
                            .child(self.setting_divider(p))
                            .child(self.schedule_option_row(
                                i18n::pick(lang, "长会话自动轮转", "Context Rollover"),
                                None,
                                self.render_schedule_select_trigger("rollover", p, cx),
                                p,
                            ))
                    })
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(i18n::pick(lang, "智能体", "Agent"), None, self.render_schedule_select_trigger("agent", p, cx), p))
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(i18n::pick(lang, "模型选择", "Model"), None, self.render_schedule_select_trigger("model", p, cx), p))
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(i18n::pick(lang, "强度", "Effort"), None, self.render_schedule_select_trigger("effort", p, cx), p))
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(
                        i18n::pick(lang, "获取所有已启用 Agent 会话内容", "Access all enabled Agents' sessions"),
                        Some(i18n::pick(
                            lang,
                            "运行前注入只读会话摘要并挂载只读 Workspace MCP（日报/周报必备）",
                            "Injects redacted cross-agent digest & mounts read-only Workspace MCP",
                        )),
                        self.toggle_btn(
                            "tg-sched-ws-mcp",
                            ws_insp,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.schedule_ui.draft.workspace_inspection_enabled = !this.schedule_ui.draft.workspace_inspection_enabled;
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .when(ws_insp, |el| {
                        el.child(self.setting_divider(p))
                            .child(self.schedule_option_row(
                                i18n::pick(lang, "回溯时间窗口", "Lookback Window"),
                                None,
                                self.render_schedule_select_trigger("lookback", p, cx),
                                p,
                            ))
                            .child(self.setting_divider(p))
                            .child(self.schedule_option_row(
                                i18n::pick(lang, "汇总范围过滤", "Scope Filter"),
                                None,
                                self.render_schedule_select_trigger("scope", p, cx),
                                p,
                            ))
                    })
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(
                        i18n::pick(lang, "允许使用内置浏览器巡检", "Allow Built-in Browser MCP"),
                        Some(i18n::pick(
                            lang,
                            "定时打开页面检查 UI、控制台报错并截图",
                            "Inspects web pages, console errors, and screenshots",
                        )),
                        self.toggle_btn(
                            "tg-sched-brw-mcp",
                            browser_mcp,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.schedule_ui.draft.enable_browser_mcp = !this.schedule_ui.draft.enable_browser_mcp;
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(
                        i18n::pick(lang, "无人值守沙箱", "Unattended Sandbox"),
                        None,
                        self.render_schedule_select_trigger("unattended", p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(
                        i18n::pick(lang, "休眠错过策略", "Missed Run Policy"),
                        None,
                        self.render_schedule_select_trigger("missed", p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.schedule_option_row(i18n::pick(lang, "并发防重叠", "Concurrency"), None, self.render_schedule_select_trigger("conc", p, cx), p))
            })
    }
}
