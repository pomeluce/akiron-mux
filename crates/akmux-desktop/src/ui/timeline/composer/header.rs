//! Composer upper overlays: multi-trigger popup, attachment/annotation chips bar, and blank-draft Host/Space shelf (`#3`, `5`).

use akmux_protocol::{BrowserAnnotation, ThreadSpace};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::token_icon_for_id;
use crate::composer_triggers::{ComposerMentionChip, ComposerMentionKind};
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Multi-trigger popup (`/`, `@`, `$`, `#`) directly above composer with default index-0 highlight (`5`).
    pub(in crate::ui) fn render_trigger_popup(&self, current_text: &str, current_cursor: usize, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let lang = self.state.language;
        self.build_trigger_popup_rows(current_text, current_cursor).map(|(_, title_key, rows)| {
            let selected_idx = self.trigger_selected_index.min(rows.len().saturating_sub(1));
            let mut list = div()
                .w_full()
                .max_h(px(280.))
                .id("composer-trigger-popup-scroll")
                .overflow_y_scroll()
                .p_2()
                .rounded_xl()
                .bg(rgb(p.popover_bg))
                .border_1()
                .border_color(rgb(p.border_strong))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_secondary))
                        .child(i18n::text(lang, title_key)),
                );

            for (idx, row) in rows.into_iter().enumerate() {
                let is_selected = idx == selected_idx;
                let action = row.action;
                list = list.child(
                    div()
                        .id(SharedString::from(format!("trigger-item-{idx}")))
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .bg(if is_selected { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_trigger_action(action.clone(), window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(20.))
                                        .h(px(20.))
                                        .rounded_md()
                                        .flex_shrink_0()
                                        .bg(rgb(p.sidebar_bg))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(icons::lucide(row.icon, 11., if row.icon_accent { p.accent_bg } else { p.text_secondary })),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(if is_selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                        .text_color(rgb(p.text_primary))
                                        .child(row.primary),
                                )
                                .when_some(row.raw_hint, |el, hint| el.child(div().text_xs().text_color(rgb(p.text_secondary)).child(hint)))
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(row.secondary)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .when_some(row.badge, |el, badge| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(rgb(p.sidebar_bg))
                                            .text_xs()
                                            .text_color(rgb(p.text_secondary))
                                            .child(badge),
                                    )
                                })
                                .when(is_selected, |el| el.child(icons::lucide(IconName::CornerDownLeft, 12., p.text_secondary))),
                        ),
                );
            }
            list.into_any_element()
        })
    }

    /// Browser element annotations & non-inline attachment chips (`P1-7`: keep WorkspaceFile chips visible if not already typed inline).
    pub(in crate::ui) fn render_composer_chips_bar(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<Div>
    {
        let active_thread = self.state.active_thread.as_ref();
        let cur_composer_val = self.composer_input.read(cx).value().to_string();
        let mentions: Vec<&ComposerMentionChip> = self
            .state
            .current_mentions()
            .iter()
            .filter(|m| match &m.kind {
                ComposerMentionKind::Skill(_) => false,
                ComposerMentionKind::WorkspaceFile(path) => !cur_composer_val.contains(&format!("@{path}")),
                _ => true,
            })
            .collect();
        let attachments = self.state.current_attachments();
        let browser_annos: &[BrowserAnnotation] = match active_thread {
            Some(t) => self.state.drafts.get(&t.summary.id).map(|d| d.browser_annotations.as_slice()).unwrap_or(&[]),
            None => &self.state.new_thread_draft.browser_annotations,
        };
        if mentions.is_empty() && attachments.is_empty() && browser_annos.is_empty() {
            return None;
        }
        let mut chips_bar = div().flex().flex_wrap().gap_1p5();
        for att in attachments {
            let aid = att.id.clone();
            let is_img = att.mime_type.starts_with("image/");
            let size_label = crate::state::format_attachment_size(att.size_bytes);
            chips_bar = chips_bar.child(
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_lg()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(rgb(p.text_primary))
                    .child(icons::lucide(
                        if is_img { IconName::FileImage } else { IconName::Paperclip },
                        12.,
                        if is_img { p.accent_bg } else { p.text_secondary },
                    ))
                    .child(div().max_w(px(180.)).truncate().font_weight(FontWeight::MEDIUM).child(att.file_name.clone()))
                    .child(div().text_size(px(10.5)).text_color(rgb(p.text_secondary)).child(size_label))
                    .child(
                        div()
                            .id(SharedString::from(format!("rm-att-{aid}")))
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(p.text_primary)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.remove_composer_attachment(&aid);
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::X, 11., p.text_secondary)),
                    ),
            );
        }
        for chip in mentions {
            let cid = chip.id.clone();
            chips_bar = chips_bar.child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(p.text_primary))
                    .child(icons::lucide(token_icon_for_id(&chip.id), 12., p.text_secondary))
                    .child(chip.label.clone())
                    .child(
                        div()
                            .id(SharedString::from(format!("rm-chip-{cid}")))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.remove_composer_mention(&cid);
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::X, 11., p.text_secondary)),
                    ),
            );
        }
        for (idx, anno) in browser_annos.iter().enumerate() {
            chips_bar = chips_bar.child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(p.text_primary))
                    .child(icons::lucide(IconName::Crosshair, 12., p.text_secondary))
                    .child(anno.selector.clone())
                    .child(
                        div()
                            .id(SharedString::from(format!("rm-anno-{idx}")))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = &this.state.active_thread {
                                    if let Some(d) = this.state.drafts.get_mut(&t.summary.id) {
                                        if idx < d.browser_annotations.len() {
                                            d.browser_annotations.remove(idx);
                                        }
                                    }
                                } else if idx < this.state.new_thread_draft.browser_annotations.len() {
                                    this.state.new_thread_draft.browser_annotations.remove(idx);
                                }
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::X, 11., p.text_secondary)),
                    ),
            );
        }
        Some(chips_bar)
    }

    /// Protruding top shelf for new blank conversations (`#3`):
    /// Slightly narrower (`mx_4`), lighter-gray / elevated surface protruding behind the composer top edge;
    /// displays ONLY Host + Session/Project (and Local/Worktree when in Project Space). Hidden once chat starts!
    pub(in crate::ui) fn render_draft_top_shelf(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        if self.state.active_thread.is_some() {
            return None;
        }
        let lang = self.state.language;
        let host_label = i18n::host_display_name(lang, self.state.active_host_info());
        let (space_label, is_project_space) = match self.state.new_thread_draft.space {
            ThreadSpace::Project => {
                let pname = self
                    .state
                    .new_thread_draft
                    .project_id
                    .as_deref()
                    .and_then(|pid| self.state.projects.iter().find(|pr| pr.id == pid))
                    .map(|pr| pr.alias.clone().unwrap_or_else(|| pr.name.clone()))
                    .unwrap_or_else(|| i18n::text(lang, "nav.project_space").to_owned());
                (pname, true)
            }
            _ => {
                let gname = self
                    .state
                    .new_thread_draft
                    .group_id
                    .as_deref()
                    .and_then(|gid| self.state.session_groups.iter().find(|g| g.id == gid))
                    .map(|g| g.name.clone())
                    .unwrap_or_else(|| i18n::text(lang, "nav.session_space").to_owned());
                (gname, false)
            }
        };
        let wt_active = self.state.new_thread_draft.use_worktree;
        let shelf_bg = if p.is_dark { 0x262626 } else { 0xF3F3F3 };

        Some(
            div()
                .mx_4()
                .px_3()
                .py_1p5()
                .rounded_t_xl()
                .bg(rgb(shelf_bg))
                .border_t_1()
                .border_l_1()
                .border_r_1()
                .border_color(rgb(p.border))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        // Host selector
                        .child(
                            div()
                                .id("btn-composer-host")
                                .relative()
                                .h(px(24.))
                                .px_2()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .text_color(rgb(p.text_primary))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let target = ActiveOverlay::HostPicker { anchor: "composer-host" };
                                    this.active_overlay = if this.active_overlay == target { ActiveOverlay::None } else { target };
                                    cx.notify();
                                }))
                                .child(self.anchor_tracker("composer-host"))
                                .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(rgb(p.status_ok)))
                                .child(host_label)
                                .child(icons::lucide(IconName::ChevronDown, 12., p.text_secondary)),
                        )
                        .child(div().w(px(1.)).h(px(12.)).bg(rgb(p.border_strong)))
                        // Session / Project selector
                        .child(
                            div()
                                .id("btn-composer-space")
                                .relative()
                                .h(px(24.))
                                .px_2()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .text_color(rgb(p.text_primary))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_overlay = if this.active_overlay == ActiveOverlay::ComposerProjectPicker {
                                        ActiveOverlay::None
                                    } else {
                                        ActiveOverlay::ComposerProjectPicker
                                    };
                                    cx.notify();
                                }))
                                .child(self.anchor_tracker("composer-space"))
                                .child(icons::lucide(
                                    if is_project_space { IconName::Folder } else { IconName::MessageSquare },
                                    12.,
                                    p.text_secondary,
                                ))
                                .child(space_label)
                                .child(icons::lucide(IconName::ChevronDown, 12., p.text_secondary)),
                        ),
                )
                .when(is_project_space, |el| {
                    el.child(
                        div()
                            .id("btn-composer-worktree")
                            .relative()
                            .h(px(22.))
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .bg(if wt_active { rgb(p.active_bg) } else { rgb(shelf_bg) })
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_secondary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_overlay = if this.active_overlay == ActiveOverlay::ComposerWorktreePicker {
                                    ActiveOverlay::None
                                } else {
                                    ActiveOverlay::ComposerWorktreePicker
                                };
                                cx.notify();
                            }))
                            .child(self.anchor_tracker("composer-worktree"))
                            .when(wt_active, |el2| el2.child(icons::lucide(IconName::GitBranch, 11., p.text_primary)))
                            .child(if wt_active {
                                i18n::text(lang, "composer.mode_worktree")
                            } else {
                                i18n::text(lang, "composer.mode_local")
                            }),
                    )
                })
                .into_any_element(),
        )
    }
}
