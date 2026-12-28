//! Skill Detail, Create New Skill, 3-Mode Import Skill, and Skill File Editor modals (`#8`, `#17`).

use akmux_protocol::*;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::HostBrowserPurpose;
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Concise Skill detail view (`#8`): Name, Description, Scope, Agent toggles, and rendered `SKILL.md` only.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn overlay_skill_detail_modal(
        &self,
        skill_path: String,
        skill_name: String,
        description: String,
        scope: SkillScope,
        read_only: bool,
        markdown: String,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement
    {
        let lang = self.state.language;
        let path_edit = skill_path.clone();
        let name_edit = skill_name.clone();
        let scope_txt = crate::ui::settings::skills::scope_badge(lang, scope);
        let md_body = if markdown.trim().is_empty() {
            i18n::pick(lang, "_暂无 SKILL.md 正文内容_", "_No SKILL.md body content_").to_owned()
        } else {
            markdown
        };

        self.modal_box(680., &skill_name, p, cx)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(p.sidebar_bg))
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .child(scope_txt),
                    )
                    .when(!description.trim().is_empty(), |el| {
                        el.child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.text_secondary)).child(description))
                    }),
            )
            .child(
                div()
                    .id("skill-detail-md-scroll")
                    .max_h(px(460.))
                    .overflow_y_scroll()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(self.render_markdown_view(SharedString::from(format!("sk-detail-{skill_name}")), md_body, p, cx)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .when(!read_only, |el| {
                        el.child(self.secondary_btn(
                            "btn-skill-detail-edit",
                            i18n::pick(lang, "编辑文件", "Edit Files"),
                            p,
                            cx.listener(move |this, _, window, cx| {
                                this.open_skill_file_editor(&path_edit, &name_edit, window, cx);
                            }),
                        ))
                    })
                    .child(self.primary_btn(
                        "btn-skill-detail-close",
                        i18n::pick(lang, "关闭", "Close"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    )),
            )
    }

    pub(in crate::ui) fn overlay_new_skill_modal(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let scope = self.skill_ui.target_scope;
        self.modal_box(900., i18n::text(lang, "modal.new_skill"), p, cx)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(220.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                Language::ZhCn => "技能名称（kebab-case）",
                                Language::English => "Skill Name (kebab-case)",
                            }))
                            .child(Input::new(&self.skill_ui.name_input)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                                Language::ZhCn => "简短描述",
                                Language::English => "Description",
                            }))
                            .child(Input::new(&self.skill_ui.desc_input)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_1p5()
                    .child(self.seg_btn(
                        "ns-sh",
                        i18n::text(lang, "set.skill.scope_shared"),
                        scope == SkillScope::SharedGlobal,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.skill_ui.target_scope = SkillScope::SharedGlobal;
                            cx.notify();
                        }),
                    ))
                    .child(self.seg_btn(
                        "ns-pr",
                        i18n::text(lang, "set.skill.scope_project"),
                        scope == SkillScope::Project,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.skill_ui.target_scope = SkillScope::Project;
                            cx.notify();
                        }),
                    )),
            )
            .child(self.render_skill_package_workspace(false, p, cx))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-create-skill-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-create-skill-save",
                        i18n::text(lang, "action.create"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.flush_active_skill_editor_file(cx);
                            let name = this.skill_ui.name_input.read(cx).value().trim().to_owned();
                            let desc = this.skill_ui.desc_input.read(cx).value().trim().to_owned();
                            let files = this.skill_ui.editor_files.clone();
                            if !name.is_empty()
                                && this
                                    .state
                                    .save_skill_package(name, desc, this.skill_ui.target_scope, this.skill_ui.target_agent, None, files)
                                    .is_ok()
                            {
                                this.active_overlay = ActiveOverlay::None;
                            }
                            cx.notify();
                        }),
                    )),
            )
    }

    /// 3-Mode Skill Import Modal (`#17`): ZIP Archive (Cross-Host File Browser) / Online URL (.zip or Git) / Local Folder.
    pub(in crate::ui) fn overlay_import_skill_modal(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let mode = self.skill_ui.import_mode;
        let scope = self.skill_ui.target_scope;
        let hint = match (mode, lang) {
            (0, Language::ZhCn) => "选择主机上的 .zip 技能压缩包（包含 SKILL.md 及可选 scripts/references）：",
            (0, Language::English) => "Select a .zip skill archive on this Host (containing SKILL.md & optional scripts/references):",
            (1, Language::ZhCn) => "输入在线 .zip 下载链接或 Git 仓库地址（https://...）：",
            (1, Language::English) => "Enter an online .zip URL or Git repository URL (https://...):",
            (_, Language::ZhCn) => "选择包含 SKILL.md 的本地技能目录：",
            (_, Language::English) => "Select a local folder containing SKILL.md:",
        };

        self.modal_box(540., i18n::text(lang, "modal.import_skill"), p, cx)
            .child(
                div()
                    .flex()
                    .gap_1p5()
                    .child(self.seg_btn(
                        "sk-imp-zip",
                        match lang {
                            Language::ZhCn => "ZIP 压缩包",
                            Language::English => "ZIP Archive",
                        },
                        mode == 0,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.skill_ui.import_mode = 0;
                            cx.notify();
                        }),
                    ))
                    .child(self.seg_btn(
                        "sk-imp-url",
                        match lang {
                            Language::ZhCn => "在线 URL",
                            Language::English => "Online URL",
                        },
                        mode == 1,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.skill_ui.import_mode = 1;
                            cx.notify();
                        }),
                    ))
                    .child(self.seg_btn(
                        "sk-imp-dir",
                        match lang {
                            Language::ZhCn => "本地目录",
                            Language::English => "Local Folder",
                        },
                        mode == 2,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.skill_ui.import_mode = 2;
                            cx.notify();
                        }),
                    )),
            )
            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(hint))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.skill_ui.import_source_input)))
                    .when(mode == 0 || mode == 2, |el| {
                        el.child(self.secondary_btn(
                            "btn-import-skill-browse",
                            match lang {
                                Language::ZhCn => "浏览…",
                                Language::English => "Browse…",
                            },
                            p,
                            cx.listener(move |this, _, window, cx| {
                                if mode == 0 {
                                    this.open_host_browser(HostBrowserPurpose::SkillImportZip, vec!["zip".into()], window, cx);
                                } else {
                                    this.open_host_browser(HostBrowserPurpose::SkillImportFolder, Vec::new(), window, cx);
                                }
                            }),
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap_1p5()
                    .child(self.seg_btn(
                        "imp-sc-sh",
                        i18n::text(lang, "set.skill.scope_shared"),
                        scope == SkillScope::SharedGlobal,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.skill_ui.target_scope = SkillScope::SharedGlobal;
                            cx.notify();
                        }),
                    ))
                    .child(self.seg_btn(
                        "imp-sc-pr",
                        i18n::text(lang, "set.skill.scope_project"),
                        scope == SkillScope::Project,
                        p,
                        cx.listener(|t, _, _, cx| {
                            t.skill_ui.target_scope = SkillScope::Project;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-import-skill-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(self.primary_btn(
                        "btn-import-skill-go",
                        i18n::text(lang, "action.import"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            let src = this.skill_ui.import_source_input.read(cx).value().trim().to_owned();
                            if !src.is_empty() && this.state.import_skill(src, this.skill_ui.target_scope, this.skill_ui.target_agent).is_ok() {
                                this.active_overlay = ActiveOverlay::None;
                            }
                            cx.notify();
                        }),
                    )),
            )
    }

    pub(in crate::ui) fn overlay_skill_editor_modal(&self, skill_path: String, skill_name: String, read_only: bool, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let path_save = skill_path.clone();
        self.modal_box(900., &format!("Skill — {skill_name}"), p, cx)
            .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(skill_path.clone()))
            .child(self.render_skill_package_workspace(read_only, p, cx))
            .when(!read_only, |el| {
                el.child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(self.secondary_btn(
                            "btn-skill-editor-cancel",
                            i18n::text(lang, "action.cancel"),
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.skill_ui.editor_deleted_files.clear();
                                this.active_overlay = ActiveOverlay::None;
                                cx.notify();
                            }),
                        ))
                        .child(self.primary_btn(
                            "btn-skill-editor-save",
                            i18n::text(lang, "action.save"),
                            p,
                            cx.listener(move |this, _, _, cx| {
                                this.flush_active_skill_editor_file(cx);
                                let files = this.skill_ui.editor_files.clone();
                                let deleted = std::mem::take(&mut this.skill_ui.editor_deleted_files);
                                let mut ok = true;
                                for d in &deleted {
                                    if !files.iter().any(|f| &f.rel_path == d) {
                                        let _ = this.state.delete_skill_file(&path_save, d);
                                    }
                                }
                                for f in &files {
                                    if this.state.save_skill_file(&path_save, &f.rel_path, f.content.clone()).is_err() {
                                        ok = false;
                                        break;
                                    }
                                }
                                if ok {
                                    let _ = this.state.refresh_skills();
                                    this.active_overlay = ActiveOverlay::None;
                                }
                                cx.notify();
                            }),
                        )),
                )
            })
    }
}
