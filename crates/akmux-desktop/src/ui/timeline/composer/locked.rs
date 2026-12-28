//! ChatGPT-style "Open in another app" lock banner replacing the composer when externally locked (`#2`).

use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::{icons, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_locked_composer_card(&self, thread_id: &str, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        let lang = self.state.language;
        let tid_retry = thread_id.to_owned();
        div()
            .w_full()
            .max_w(px(780.))
            .mx_auto()
            .px_4()
            .py_3()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_sm()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(icons::lucide(IconName::Lock, 16., p.text_secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(i18n::text(lang, "lock.title")),
                            )
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "lock.subtitle"))),
                    ),
            )
            .child(div().w(px(1.)).h(px(28.)).flex_shrink_0().bg(rgb(p.border)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("btn-lock-retry")
                            .h(px(30.))
                            .px_2p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.state.reload_thread(&tid_retry);
                                cx.notify();
                            }))
                            .child(i18n::text(lang, "lock.retry")),
                    )
                    .child(
                        div()
                            .id("btn-lock-fork")
                            .h(px(30.))
                            .px_2p5()
                            .rounded_lg()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.state.fork_active_thread();
                                cx.notify();
                            }))
                            .child(i18n::text(lang, "lock.fork")),
                    ),
            )
            .into_any_element()
    }
}
