//! Blank New Chat welcome canvas with host/space badge and starter prompt pills (`D13`).

use akmux_protocol::ThreadSpace;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_welcome_canvas(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let host_name = i18n::host_display_name(lang, self.state.active_host_info());
        let target_desc = match self.state.new_thread_draft.space {
            ThreadSpace::Project => self
                .state
                .new_thread_draft
                .project_id
                .as_deref()
                .and_then(|pid| self.state.projects.iter().find(|pr| pr.id == pid))
                .map(|pr| format!("{} · {}", pr.alias.as_deref().unwrap_or(&pr.name), pr.root_path))
                .unwrap_or_else(|| i18n::text(lang, "nav.project_space").to_owned()),
            _ => self
                .state
                .new_thread_draft
                .group_id
                .as_deref()
                .and_then(|gid| self.state.session_groups.iter().find(|g| g.id == gid))
                .map(|g| format!("{} / {}", i18n::text(lang, "nav.session_space"), g.name))
                .unwrap_or_else(|| i18n::text(lang, "nav.session_space").to_owned()),
        };

        let starters = match lang {
            i18n::Language::ZhCn => [
                ("分析当前项目架构", "请分析当前工作区的整体模块架构与关键入口文件。"),
                ("审查未提交改动", "请查看当前 Git Diff，指出潜在缺陷和可优化点。"),
                ("打开页面检查 UI", "/browser http://127.0.0.1:5173"),
                ("整理今日工作总结", "请汇总我今天各个会话的进展并输出结构化日报。"),
            ],
            i18n::Language::English => [
                ("Analyze architecture", "Analyze the module architecture and key entrypoints of this workspace."),
                ("Review Git diff", "Review uncommitted Git changes and highlight risks or improvements."),
                ("Inspect live UI", "/browser http://127.0.0.1:5173"),
                ("Daily progress recap", "Summarize today's progress across active threads into a concise report."),
            ],
        };

        let mut starter_row = div().flex().flex_wrap().justify_center().gap_2();
        for (idx, (label, prompt)) in starters.into_iter().enumerate() {
            starter_row = starter_row.child(
                div()
                    .id(SharedString::from(format!("starter-pill-{idx}")))
                    .px_3()
                    .py_1p5()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .text_xs()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.composer_input.update(cx, |inp, cx| {
                            inp.set_value(prompt, window, cx);
                            inp.focus(window, cx);
                        });
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        div()
            .py_16()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "timeline.welcome_title")),
            )
            .child(
                div()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .child(format!("{host_name}  ·  {target_desc}")),
            )
            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "timeline.empty_hint")))
            .child(starter_row)
    }
}
