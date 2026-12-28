//! Settings → Code Review (`9i`, `#18`: Enable Code Navigation, Review Language, Global Guidelines,
//! and Per-Project Expandable Accordion Rule Editor Cards).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_settings_code_review(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;

        let mut projects_col = div().flex().flex_col().gap_2();
        if self.state.projects.is_empty() {
            projects_col = projects_col.child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "暂无已注册项目。请在侧栏项目分区添加代码仓库后再配置单项目审查规则。",
                Language::English => "No registered projects yet. Add a repository in Project Space to configure per-project review rules.",
            }));
        } else {
            for (idx, pr) in self.state.projects.iter().enumerate() {
                let pid = pr.id.clone();
                let pid_toggle = pr.id.clone();
                let pid_save = pr.id.clone();
                let pid_reset = pr.id.clone();
                let pname = pr.alias.as_deref().unwrap_or(&pr.name).to_owned();
                let rule = ws.project_review_rules.get(&pid).cloned().unwrap_or_default();
                let has_custom = !rule.trim().is_empty();
                let expanded = self.review_rule_project_id.as_deref() == Some(pid.as_str());

                let mut card = div()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(if expanded { rgb(p.border_strong) } else { rgb(p.border) })
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(SharedString::from(format!("cr-proj-{idx}")))
                            .px_3p5()
                            .py_2p5()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.review_rule_project_id.as_deref() == Some(pid_toggle.as_str()) {
                                    this.review_rule_project_id = None;
                                } else {
                                    this.review_rule_project_id = Some(pid_toggle.clone());
                                    let cur = this.state.host_workspace_settings.project_review_rules.get(&pid_toggle).cloned().unwrap_or_default();
                                    this.review_project_rule_input.update(cx, |i, cx| {
                                        i.set_value(cur, window, cx);
                                        i.focus(window, cx);
                                    });
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(lucide(IconName::Folder, 14., p.text_secondary))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).truncate().child(pname))
                                                    .when_some(pr.current_branch.as_deref(), |el, br| {
                                                        el.child(
                                                            div()
                                                                .px_1p5()
                                                                .py_0p5()
                                                                .rounded_md()
                                                                .bg(rgb(p.card_bg))
                                                                .border_1()
                                                                .border_color(rgb(p.border))
                                                                .text_size(px(10.))
                                                                .text_color(rgb(p.text_secondary))
                                                                .child(br.to_owned()),
                                                        )
                                                    }),
                                            )
                                            .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(if has_custom {
                                                rule.lines().next().unwrap_or_default().to_owned()
                                            } else {
                                                match lang {
                                                    Language::ZhCn => "继承全局审查规范",
                                                    Language::English => "Inherits global review guidelines",
                                                }
                                                .to_owned()
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(rgb(p.card_bg))
                                            .border_1()
                                            .border_color(if has_custom { rgb(p.border_strong) } else { rgb(p.border) })
                                            .text_size(px(10.5))
                                            .text_color(if has_custom { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                                            .child(match (lang, has_custom) {
                                                (Language::ZhCn, true) => "已自定义",
                                                (Language::ZhCn, false) => "继承全局",
                                                (Language::English, true) => "Custom",
                                                (Language::English, false) => "Global",
                                            }),
                                    )
                                    .child(lucide(if expanded { IconName::ChevronUp } else { IconName::ChevronDown }, 14., p.text_secondary)),
                            ),
                    );

                // Expandable multi-line rule editor inside the card (`#18`)
                if expanded {
                    card = card.child(
                        div()
                            .p_3p5()
                            .border_t_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.card_bg))
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                Language::ZhCn => "针对该仓库的专属审查规则（留空则自动继承上方全局审查规范）：",
                                Language::English => "Repository-specific code review instructions (leave blank to inherit global guidelines):",
                            }))
                            .child(Textarea::new(&self.review_project_rule_input))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(div().when(has_custom, |el| {
                                        el.child(self.secondary_btn(
                                            SharedString::from(format!("btn-cr-reset-{idx}")),
                                            match lang {
                                                Language::ZhCn => "恢复继承全局",
                                                Language::English => "Reset to Global",
                                            },
                                            p,
                                            cx.listener(move |this, _, window, cx| {
                                                let mut next = this.state.host_workspace_settings.clone();
                                                next.project_review_rules.remove(&pid_reset);
                                                if this.state.save_host_workspace_settings(next).is_ok() {
                                                    this.review_project_rule_input.update(cx, |i, cx| i.set_value("", window, cx));
                                                    this.state.push_toast(
                                                        ToastLevel::Success,
                                                        match this.state.language {
                                                            Language::ZhCn => "已恢复继承全局审查规范",
                                                            Language::English => "Reset to global review guidelines",
                                                        },
                                                    );
                                                }
                                                cx.notify();
                                            }),
                                        ))
                                    }))
                                    .child(self.primary_btn(
                                        SharedString::from(format!("btn-cr-save-{idx}")),
                                        match lang {
                                            Language::ZhCn => "保存项目规则",
                                            Language::English => "Save Project Rule",
                                        },
                                        p,
                                        cx.listener(move |this, _, _, cx| {
                                            let val = this.review_project_rule_input.read(cx).value().trim().to_owned();
                                            let mut next = this.state.host_workspace_settings.clone();
                                            if val.is_empty() {
                                                next.project_review_rules.remove(&pid_save);
                                            } else {
                                                next.project_review_rules.insert(pid_save.clone(), val);
                                            }
                                            if this.state.save_host_workspace_settings(next).is_ok() {
                                                this.state.push_toast(
                                                    ToastLevel::Success,
                                                    match this.state.language {
                                                        Language::ZhCn => "项目审查规则已保存",
                                                        Language::English => "Project review rule saved",
                                                    },
                                                );
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    );
                }

                projects_col = projects_col.child(card);
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.code_review")),
            )
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        i18n::text(lang, "set.cr.code_nav"),
                        i18n::text(lang, "set.cr.code_nav_desc"),
                        self.toggle_btn(
                            "tg-cr-nav",
                            ws.code_review_navigation,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.code_review_navigation = !next.code_review_navigation;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.cr.language"),
                        i18n::text(lang, "set.cr.language_desc"),
                        {
                            let cr_lang_lbl = match ws.code_review_language.as_str() {
                                "zh-CN" => "简体中文",
                                "en" => "English",
                                _ => i18n::text(lang, "set.cr.lang_auto"),
                            };
                            self.dropdown_trigger("dd-cr-lang", "code_review_lang", cr_lang_lbl.to_owned(), None, false, p, cx)
                        },
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.cr.split_default"),
                        i18n::text(lang, "set.cr.split_default_desc"),
                        self.toggle_btn(
                            "tg-cr-split",
                            ws.code_review_default_split,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.code_review_default_split = !next.code_review_default_split;
                                t.state.diff_split_mode = next.code_review_default_split;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
            // Global Review Guidelines
            .child(self.settings_section_heading(i18n::text(lang, "set.cr.global_guidelines"), p))
            .child(
                self.settings_card(p)
                    .child(Textarea::new(&self.review_guidelines_input))
                    .child(div().flex().justify_end().child(self.primary_btn(
                        "btn-save-cr-guidelines",
                        i18n::text(lang, "action.save"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            let mut next = this.state.host_workspace_settings.clone();
                            next.code_review_guidelines = this.review_guidelines_input.read(cx).value().trim().to_owned();
                            if this.state.save_host_workspace_settings(next).is_ok() {
                                this.state.push_toast(
                                    ToastLevel::Success,
                                    match this.state.language {
                                        Language::ZhCn => "代码审查规范已保存",
                                        Language::English => "Code review guidelines saved",
                                    },
                                );
                            }
                            cx.notify();
                        }),
                    ))),
            )
            // Per-Project Expandable Accordion Cards (`#18`)
            .child(self.settings_section_heading(i18n::text(lang, "set.cr.projects"), p))
            .child(self.settings_card(p).child(projects_col))
    }
}
