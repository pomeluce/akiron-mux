//! Interactive zoomable Mermaid diagram Lightbox modal (`#24`).

use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::mermaid_card::{clamp_mermaid_zoom, get_or_render_mermaid};
use super::{icons, ActiveOverlay, AkironMuxApp};
use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;

impl AkironMuxApp
{
    /// Interactive zoomable Mermaid lightbox modal (`#24`).
    pub(in crate::ui) fn overlay_mermaid_lightbox(&self, code: String, kind_label: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let win_sz = self.get_window_size();
        let modal_w = (f32::from(win_sz.width) * 0.90).clamp(640.0, 1280.0);
        let modal_h = (f32::from(win_sz.height) * 0.86).clamp(440.0, 860.0);
        let zoom = clamp_mermaid_zoom(self.mermaid_zoom);
        let show_source = self.mermaid_lightbox_show_source;
        let rendered = get_or_render_mermaid(&code, p.is_dark);
        let (nat_w, nat_h) = rendered.as_ref().map(|r| (r.width, r.height)).unwrap_or((640.0, 360.0));
        let fit_zoom = clamp_mermaid_zoom(((modal_w - 64.0) / nat_w.max(1.0)).min((modal_h - 110.0) / nat_h.max(1.0)));

        let code_copy = code.clone();
        let copied_toast = i18n::text(lang, "toast.copied");

        type ClickFn = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
        let zoom_btn = |id: &'static str, icon: IconName, on_click: ClickFn| {
            div()
                .id(id)
                .w(px(28.))
                .h(px(28.))
                .rounded_md()
                .cursor_pointer()
                .bg(rgb(p.card_bg))
                .border_1()
                .border_color(rgb(p.border))
                .hover(|s| s.bg(rgb(p.hover_bg)))
                .flex()
                .items_center()
                .justify_center()
                .on_click(move |ev, w, cx| on_click(ev, w, cx))
                .child(icons::lucide(icon, 13., p.text_primary))
        };

        let header = div()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.sidebar_bg))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icons::lucide(IconName::GitBranch, 14., p.accent_bg))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_primary))
                            .child(format!("Mermaid · {kind_label}")),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(11.))
                            .text_color(rgb(p.text_secondary))
                            .child(format!("{:.0} × {:.0}", nat_w, nat_h)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(zoom_btn(
                        "mmd-lb-zoom-out",
                        IconName::ZoomOut,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.mermaid_zoom = clamp_mermaid_zoom(this.mermaid_zoom - 0.25);
                            cx.notify();
                        })),
                    ))
                    .child(
                        div()
                            .id("mmd-lb-zoom-reset")
                            .h(px(28.))
                            .px_2p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mermaid_zoom = 1.0;
                                cx.notify();
                            }))
                            .child(format!("{}%", (zoom * 100.0).round() as u32)),
                    )
                    .child(zoom_btn(
                        "mmd-lb-zoom-in",
                        IconName::ZoomIn,
                        Box::new(cx.listener(|this, _, _, cx| {
                            this.mermaid_zoom = clamp_mermaid_zoom(this.mermaid_zoom + 0.25);
                            cx.notify();
                        })),
                    ))
                    .child(
                        div()
                            .id("mmd-lb-fit")
                            .h(px(28.))
                            .px_2p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.mermaid_zoom = fit_zoom;
                                cx.notify();
                            }))
                            .child(match lang {
                                Language::ZhCn => "适应窗口",
                                Language::English => "Fit",
                            }),
                    )
                    .child(
                        div()
                            .id("mmd-lb-toggle")
                            .h(px(28.))
                            .px_2p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.mermaid_lightbox_show_source = !this.mermaid_lightbox_show_source;
                                cx.notify();
                            }))
                            .child(match (lang, show_source) {
                                (Language::ZhCn, false) => "源码",
                                (Language::ZhCn, true) => "图表",
                                (Language::English, false) => "Source",
                                (Language::English, true) => "Diagram",
                            }),
                    )
                    .child(
                        div()
                            .id("mmd-lb-copy")
                            .h(px(28.))
                            .px_2p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(p.card_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(code_copy.clone()));
                                this.state.push_toast(ToastLevel::Success, copied_toast);
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::Copy, 12., p.text_secondary))
                            .child(i18n::text(lang, "code.copy")),
                    )
                    .child(
                        div()
                            .id("mmd-lb-close")
                            .w(px(28.))
                            .h(px(28.))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_overlay = ActiveOverlay::None;
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::X, 15., p.text_secondary)),
                    ),
            );

        let canvas: AnyElement = if let Some(svg) = rendered.filter(|_| !show_source) {
            let w = (svg.width * zoom).max(160.0);
            let h = (svg.height * zoom).max(100.0);
            let vp_w = (modal_w - 2.0).max(320.0);
            let vp_h = (modal_h - 54.0).max(240.0);
            let stage_w = (w + 64.0).max(vp_w);
            let stage_h = (h + 64.0).max(vp_h);
            let diagram_bg = if p.is_dark { rgb(0x1B1C20) } else { rgb(0xFFFFFF) };
            // Never place `items_center` / `justify_center` directly on the `overflow_scroll` element:
            // flexbox centering pushes oversized zoomed children into unreachable negative scroll coordinates (`#40`).
            // Instead, size an inner stage to `max(content + margin, viewport)` so small diagrams center cleanly
            // while zoomed diagrams always start at `(0, 0)` and scroll smoothly from top-left to bottom-right.
            div()
                .id("mmd-lb-canvas-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .bg(diagram_bg)
                .overflow_scroll()
                .child(
                    div()
                        .w(px(stage_w))
                        .h(px(stage_h))
                        .p_8()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(svg.image).w(px(w)).h(px(h)).flex_shrink_0().object_fit(ObjectFit::Contain)),
                )
                .into_any_element()
        } else {
            let src_md = format!("```mermaid\n{code}\n```");
            div()
                .id("mmd-lb-src-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_5()
                .child(self.render_markdown_view("mmd-lb-src".into(), src_md, p, cx))
                .into_any_element()
        };

        div()
            .w(px(modal_w))
            .h(px(modal_h))
            .rounded_2xl()
            .bg(rgb(p.popover_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(canvas)
    }
}
