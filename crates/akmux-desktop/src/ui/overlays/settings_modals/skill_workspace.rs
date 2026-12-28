//! Shared 2-Pane Multi-File Skill Package Editor workspace (`#12`, `#17`).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Shared 2-Pane Multi-File Skill Package Editor (`#12`, `#17`):
    /// - Left: dynamic Directory & File tree with `[+ 目录]` / `[+ 文件]` buttons (no hardcoded presets)
    /// - Right: full-height Markdown / code editor filling 100% of remaining vertical space.
    pub(in crate::ui) fn render_skill_package_workspace(&self, read_only: bool, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let active_rel = self.skill_ui.editor_active_file.clone();
        let selected_dir = self.skill_ui.editor_selected_dir.clone();
        let add_mode = self.skill_ui.editor_add_mode;
        let rows = self.build_skill_tree_rows();

        let mut tree_list = div().id("skill-pkg-files-scroll").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap_0p5();
        for (idx, (rel, name, depth, is_dir)) in rows.into_iter().enumerate() {
            let indent = (depth as f32) * 14.0;
            if is_dir {
                let is_sel = selected_dir.as_deref() == Some(rel.as_str());
                let is_collapsed = self.skill_ui.editor_collapsed_dirs.contains(&rel);
                let dir_click = rel.clone();
                let dir_del = rel.clone();
                tree_list = tree_list.child(
                    div()
                        .id(SharedString::from(format!("sk-pkg-d-{idx}")))
                        .pl(px(8.0 + indent))
                        .pr_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(if is_sel { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.skill_ui.editor_selected_dir.as_deref() == Some(dir_click.as_str()) {
                                if this.skill_ui.editor_collapsed_dirs.contains(&dir_click) {
                                    this.skill_ui.editor_collapsed_dirs.remove(&dir_click);
                                } else {
                                    this.skill_ui.editor_collapsed_dirs.insert(dir_click.clone());
                                }
                            } else {
                                this.skill_ui.editor_selected_dir = Some(dir_click.clone());
                                this.skill_ui.editor_collapsed_dirs.remove(&dir_click);
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(lucide(if is_collapsed { IconName::ChevronRight } else { IconName::ChevronDown }, 11., p.text_secondary))
                                .child(lucide(IconName::Folder, 12., if is_sel { p.text_primary } else { p.text_secondary }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text_primary))
                                        .truncate()
                                        .child(name),
                                ),
                        )
                        .when(!read_only, |el| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("sk-pkg-rmd-{idx}")))
                                    .p_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.active_bg)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        let prefix = format!("{dir_del}/");
                                        let removed_files: Vec<String> = this
                                            .skill_ui
                                            .editor_files
                                            .iter()
                                            .filter(|f| f.rel_path.starts_with(&prefix))
                                            .map(|f| f.rel_path.clone())
                                            .collect();
                                        for rf in removed_files {
                                            if !this.skill_ui.editor_deleted_files.contains(&rf) {
                                                this.skill_ui.editor_deleted_files.push(rf);
                                            }
                                        }
                                        this.skill_ui.editor_files.retain(|f| !f.rel_path.starts_with(&prefix));
                                        this.skill_ui.editor_dirs.retain(|d| d != &dir_del && !d.starts_with(&prefix));
                                        if this.skill_ui.editor_selected_dir.as_deref().is_some_and(|s| s == dir_del || s.starts_with(&prefix)) {
                                            this.skill_ui.editor_selected_dir = None;
                                        }
                                        if this.skill_ui.editor_active_file.starts_with(&prefix) {
                                            this.select_skill_editor_file("SKILL.md".into(), window, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::X, 11., p.status_error)),
                            )
                        }),
                );
            } else {
                let rel_sel = rel.clone();
                let rel_del = rel.clone();
                let is_active = rel == active_rel;
                let is_skill_md = rel.eq_ignore_ascii_case("SKILL.md");
                let icon = if rel.ends_with(".sh") || rel.ends_with(".py") || rel.ends_with(".js") || rel.ends_with(".ts") {
                    IconName::Terminal
                } else {
                    IconName::FileText
                };

                tree_list = tree_list.child(
                    div()
                        .id(SharedString::from(format!("sk-pkg-f-{idx}")))
                        .pl(px(14.0 + indent))
                        .pr_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(if is_active { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some((parent, _)) = rel_sel.rsplit_once('/') {
                                this.skill_ui.editor_selected_dir = Some(parent.to_owned());
                            } else {
                                this.skill_ui.editor_selected_dir = None;
                            }
                            this.select_skill_editor_file(rel_sel.clone(), window, cx);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(lucide(icon, 12., if is_active { p.text_primary } else { p.text_secondary }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .font_weight(if is_active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                        .text_color(rgb(p.text_primary))
                                        .truncate()
                                        .child(name),
                                ),
                        )
                        .when(!read_only && !is_skill_md, |el| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("sk-pkg-rm-{idx}")))
                                    .p_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.active_bg)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if !this.skill_ui.editor_deleted_files.contains(&rel_del) {
                                            this.skill_ui.editor_deleted_files.push(rel_del.clone());
                                        }
                                        this.skill_ui.editor_files.retain(|x| x.rel_path != rel_del);
                                        if this.skill_ui.editor_active_file == rel_del {
                                            this.select_skill_editor_file("SKILL.md".into(), window, cx);
                                        }
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::X, 11., p.status_error)),
                            )
                        }),
                );
            }
        }

        let left_tree = div()
            .w(px(260.))
            .h(px(480.))
            .flex_shrink_0()
            .p_2p5()
            .rounded_xl()
            .bg(rgb(p.sidebar_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_2()
            // Header + `[+ 目录]` / `[+ 文件]` buttons (`#12`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_secondary)).child(match lang {
                        Language::ZhCn => "文件目录",
                        Language::English => "Files",
                    }))
                    .when(!read_only, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .id("btn-sk-add-dir")
                                        .h(px(24.))
                                        .px_2()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(if add_mode == 2 { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
                                        .border_1()
                                        .border_color(rgb(p.secondary_btn_border))
                                        .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.secondary_btn_fg))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.skill_ui.editor_add_mode = if this.skill_ui.editor_add_mode == 2 { 0 } else { 2 };
                                            let ph = match this.state.language {
                                                Language::ZhCn => "目录名称（如 scripts）",
                                                Language::English => "Folder name (e.g. scripts)",
                                            };
                                            this.skill_ui.new_file_input.update(cx, |i, cx| {
                                                i.set_placeholder(ph, window, cx);
                                                i.set_value("", window, cx);
                                                if this.skill_ui.editor_add_mode == 2 {
                                                    i.focus(window, cx);
                                                }
                                            });
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::FolderPlus, 12., p.secondary_btn_fg))
                                        .child(match lang {
                                            Language::ZhCn => "目录",
                                            Language::English => "Folder",
                                        }),
                                )
                                .child(
                                    div()
                                        .id("btn-sk-add-file")
                                        .h(px(24.))
                                        .px_2()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(if add_mode == 1 { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
                                        .border_1()
                                        .border_color(rgb(p.secondary_btn_border))
                                        .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.secondary_btn_fg))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.skill_ui.editor_add_mode = if this.skill_ui.editor_add_mode == 1 { 0 } else { 1 };
                                            let ph = match this.state.language {
                                                Language::ZhCn => "文件名称（如 run.sh）",
                                                Language::English => "File name (e.g. run.sh)",
                                            };
                                            this.skill_ui.new_file_input.update(cx, |i, cx| {
                                                i.set_placeholder(ph, window, cx);
                                                i.set_value("", window, cx);
                                                if this.skill_ui.editor_add_mode == 1 {
                                                    i.focus(window, cx);
                                                }
                                            });
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::FilePlus, 12., p.secondary_btn_fg))
                                        .child(match lang {
                                            Language::ZhCn => "文件",
                                            Language::English => "File",
                                        }),
                                ),
                        )
                    }),
            )
            // Inline add-folder / add-file input bar (shown when user clicks Folder / File)
            .when(!read_only && add_mode != 0, |el| {
                let target_prefix = selected_dir.as_deref().map(|d| format!("{d}/")).unwrap_or_else(|| "/".into());
                el.child(
                    div()
                        .p_1p5()
                        .rounded_lg()
                        .bg(rgb(p.card_bg))
                        .border_1()
                        .border_color(rgb(p.border_strong))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(10.5))
                                .text_color(rgb(p.text_secondary))
                                .child(format!(
                                    "{} {target_prefix}",
                                    if add_mode == 2 {
                                        match lang {
                                            Language::ZhCn => "新建目录于",
                                            Language::English => "New folder in",
                                        }
                                    } else {
                                        match lang {
                                            Language::ZhCn => "新建文件于",
                                            Language::English => "New file in",
                                        }
                                    }
                                ))
                                .when(selected_dir.is_some(), |el2| {
                                    el2.child(
                                        div()
                                            .id("btn-sk-clear-parent")
                                            .cursor_pointer()
                                            .text_color(rgb(p.accent_bg))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.skill_ui.editor_selected_dir = None;
                                                cx.notify();
                                            }))
                                            .child(match lang {
                                                Language::ZhCn => "根目录",
                                                Language::English => "Root",
                                            }),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().flex_1().min_w_0().child(Input::new(&self.skill_ui.new_file_input)))
                                .child(
                                    div()
                                        .id("btn-sk-add-confirm")
                                        .w(px(30.))
                                        .h(px(30.))
                                        .flex_shrink_0()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(rgb(p.primary_btn_bg))
                                        .hover(|s| s.bg(rgb(p.primary_btn_hover)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_skill_editor_add(window, cx);
                                            cx.notify();
                                        }))
                                        .child(lucide(IconName::Check, 13., p.primary_btn_fg)),
                                ),
                        ),
                )
            })
            .child(tree_list);

        // Right-side full-height Markdown / code editor filling 100% of remaining vertical space (`#12`)
        let right_editor = div()
            .flex_1()
            .min_w_0()
            .h(px(480.))
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(active_rel))
                    .when(read_only, |el| {
                        el.child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.skill.readonly")))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(Textarea::new(&self.skill_ui.body_input).readonly(read_only).h_full()),
            );

        div().flex().gap_3().child(left_tree).child(right_editor)
    }
}
