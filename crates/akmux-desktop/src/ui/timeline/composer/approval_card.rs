//! ChatGPT / Codex-style floating Approval Card renderer docked directly above the Composer (`#1`, `#2`).
//!
//! Hard-capped height (`<= 300px`) with 1-line truncated header title, scrollable monospace preview
//! (`<= 92px`), and compact numbered vertical option rows supporting keyboard `↑`/`↓`/`Enter` + mouse.

use std::time::Duration;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::approval_draft::{
    clip_preview_chars, compact_single_line, effective_approval_options, localized_approval_option_hint, localized_approval_option_label, localized_approval_scope_label,
};
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::timeline_model::{find_pending_approval_request, wrap_long_unbroken_lines};
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    /// Renders the floating ChatGPT/Codex-style Approval Card docked directly above the Composer (`#1`, `#2`).
    pub(in crate::ui) fn render_floating_approval_card(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let thread = self.state.active_thread.as_ref()?;
        let apr = find_pending_approval_request(&thread.turns)?;
        let lang = self.state.language;
        let opts = effective_approval_options(&apr.options, lang);
        let selected_idx = if self.approval_card_draft.approval_id == apr.approval_id {
            self.approval_card_draft.selected_index.min(opts.len().saturating_sub(1))
        } else {
            0
        };
        let scope_label = localized_approval_scope_label(&apr.scope, lang);
        let tid = thread.summary.id.clone();
        let aid = apr.approval_id.clone();
        let mono_font = SharedString::from(self.effective_code_font_family());

        let mut options_col = div().w_full().min_w_0().flex().flex_col().gap_1();
        for (idx, opt) in opts.iter().enumerate() {
            let is_sel = idx == selected_idx;
            let is_deny = matches!(opt.kind, ApprovalOptionKind::DenyOnce | ApprovalOptionKind::DenyAlways);
            let label = localized_approval_option_label(opt, lang);
            let hint = localized_approval_option_hint(opt, lang);
            let tid_click = tid.clone();
            let aid_click = aid.clone();
            let opt_id = opt.option_id.clone();
            let badge_bg = if is_sel {
                if is_deny {
                    p.status_error
                } else {
                    p.accent_bg
                }
            } else {
                p.card_bg
            };
            let row_border = if is_sel {
                if is_deny {
                    p.status_error
                } else {
                    p.accent_bg
                }
            } else {
                p.border
            };

            options_col = options_col.child(
                div()
                    .id(SharedString::from(format!("apr-card-opt-{}-{idx}", apr.approval_id)))
                    .w_full()
                    .min_w_0()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if is_sel { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                    .border_1()
                    .border_color(rgb(row_border))
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .on_hover(cx.listener(move |this, entered: &bool, _, cx| {
                        if *entered && this.approval_card_draft.selected_index != idx {
                            this.approval_card_draft.selected_index = idx;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.state.respond_approval(&tid_click, &aid_click, opt_id.clone());
                        this.approval_card_draft.clear();
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(18.))
                                    .h(px(18.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(rgb(badge_bg))
                                    .border_1()
                                    .border_color(if is_sel { rgb(badge_bg) } else { rgb(p.border_strong) })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if is_sel { rgb(0xFFFFFF) } else { rgb(p.text_secondary) })
                                    .child(format!("{}", idx + 1)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if is_deny && is_sel { rgb(p.status_error) } else { rgb(p.text_primary) })
                                    .child(label),
                            )
                            .when_some(hint, |el, h| {
                                el.child(div().flex_1().min_w_0().truncate().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(h))
                            }),
                    )
                    .when(is_sel, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .px_1p5()
                                .py_0p5()
                                .rounded_md()
                                .bg(rgb(p.card_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_secondary))
                                .child(lucide(IconName::CornerDownLeft, 10., p.text_secondary))
                                .child("Enter"),
                        )
                    }),
            );
        }

        // Keep header title strictly 1 line; move any long/multi-line command into the height-capped scrollable preview (`#1`).
        let title_one_line = compact_single_line(&apr.title, 88);
        let raw_preview = if !apr.command_or_diff.trim().is_empty() {
            apr.command_or_diff.trim()
        } else if apr.title.trim().lines().count() > 1 || apr.title.trim().chars().count() > 88 {
            apr.title.trim()
        } else {
            ""
        };
        let preview_text = if raw_preview.is_empty() {
            String::new()
        } else {
            wrap_long_unbroken_lines(&clip_preview_chars(raw_preview, 3000), 80)
        };
        let has_preview = !preview_text.is_empty();

        let card = div()
            .w_full()
            .min_w_0()
            .max_h(px(300.))
            .overflow_hidden()
            .mb_2()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_md()
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .px_3p5()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(lucide(IconName::ShieldAlert, 13., p.status_warn))
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(rgb(p.active_bg))
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(scope_label),
                            )
                            .when(apr.pending_count > 1, |el| {
                                el.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(p.sidebar_bg))
                                        .text_size(px(10.5))
                                        .text_color(rgb(p.text_secondary))
                                        .child(format!("1 / {}", apr.pending_count)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(rgb(p.text_secondary))
                                    .child(i18n::pick(lang, "↑↓ 选择 · Enter 确认", "↑↓ Select · Enter Confirm")),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("apr-btn-dismiss-{}", apr.approval_id)))
                                    .w(px(22.))
                                    .h(px(22.))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dismiss_approval_card(cx);
                                    }))
                                    .child(lucide(IconName::X, 12., p.text_secondary)),
                            ),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("apr-body-{}", apr.approval_id)))
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3p5()
                    .py_2p5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .child(title_one_line),
                    )
                    .when(has_preview, |el| {
                        el.child(
                            div()
                                .id(SharedString::from(format!("apr-preview-{}", apr.approval_id)))
                                .w_full()
                                .min_w_0()
                                .flex_shrink_0()
                                .max_h(px(92.))
                                .overflow_y_scroll()
                                .overflow_x_hidden()
                                .p_2()
                                .rounded_lg()
                                .bg(rgb(p.sidebar_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .font_family(mono_font)
                                .text_size(px(11.5))
                                .text_color(rgb(p.text_primary))
                                .child(preview_text),
                        )
                    })
                    .child(options_col),
            );

        if self.state.preferences.effective_reduce_motion() {
            Some(card.into_any_element())
        } else {
            Some(
                card.with_animation(
                    SharedString::from(format!("apr-card-enter-{}", apr.approval_id)),
                    Animation::new(Duration::from_millis(160)).with_easing(ease_out_cubic),
                    |el, delta| el.opacity(0.2 + 0.8 * delta).mb(px(8.0 - (1.0 - delta) * 6.0)),
                )
                .into_any_element(),
            )
        }
    }
}
