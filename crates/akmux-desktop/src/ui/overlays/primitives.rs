//! Shared overlay positioning, backdrop animations, modal chrome, popover cards, and menu item primitives (`#35`).

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::geometry::{compute_popover_geometry, OverlayPlacement};
use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_overlay_positioned(&self, placement: OverlayPlacement, card: AnyElement, cx: &mut Context<Self>) -> AnyElement
    {
        let win = self.get_window_size();
        let win_w = f32::from(win.width).max(640.);
        let win_h = f32::from(win.height).max(480.);
        let reduce = self.state.preferences.effective_reduce_motion();
        let anim_key = SharedString::from(format!("ov-anim-{:?}", std::mem::discriminant(&self.active_overlay)));

        if matches!(placement, OverlayPlacement::CenteredModal) {
            let animated_card: AnyElement = if reduce {
                card
            } else {
                div()
                    .child(card)
                    .with_animation(anim_key, Animation::new(Duration::from_millis(155)).with_easing(ease_out_cubic), |el, delta| {
                        el.opacity(delta).mt(px((1.0 - delta) * 10.0))
                    })
                    .into_any_element()
            };
            return deferred(
                div()
                    .id("overlay-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x00000055))
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.provider_draft_dirty = false;
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .id("overlay-dialog-stop")
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(animated_card),
                    ),
            )
            .into_any_element();
        }

        let anchor_name = match &placement {
            OverlayPlacement::PopoverUp { anchor, .. } | OverlayPlacement::PopoverDown { anchor, .. } | OverlayPlacement::PopoverContext { anchor, .. } => anchor.as_str(),
            OverlayPlacement::CenteredModal => "",
        };
        let geom = compute_popover_geometry(&placement, self.get_anchor_bounds(anchor_name), win_w, win_h);
        let slide_px = if geom.use_bottom { 6.0_f32 } else { -6.0_f32 };
        let animated_card: AnyElement = if reduce {
            card
        } else {
            div()
                .max_h_full()
                .flex()
                .flex_col()
                .child(card)
                .with_animation(anim_key, Animation::new(Duration::from_millis(135)).with_easing(ease_out_cubic), move |el, delta| {
                    el.opacity(delta).mt(px((1.0 - delta) * slide_px))
                })
                .into_any_element()
        };

        let mut stop = div()
            .id("overlay-popover-stop")
            .absolute()
            .left(px(geom.left))
            .max_h(px(geom.max_height))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(animated_card);
        stop = if geom.use_bottom { stop.bottom(px(geom.pos_y)) } else { stop.top(px(geom.pos_y)) };

        deferred(
            div()
                .id("overlay-popover-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.provider_draft_dirty = false;
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }))
                .child(stop),
        )
        .into_any_element()
    }

    pub(in crate::ui) fn modal_box(&self, width: f32, title: &str, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        self.modal_box_with_badge(width, title, None, p, cx)
    }

    pub(in crate::ui) fn modal_box_with_badge(&self, width: f32, title: &str, badge: Option<&str>, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let badge_owned = badge.map(ToOwned::to_owned);
        div()
            .w(px(width))
            .p_4()
            .rounded_2xl()
            .bg(rgb(p.popover_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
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
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text_primary))
                                    .truncate()
                                    .child(title.to_owned()),
                            )
                            .when_some(badge_owned, |el, tag| {
                                el.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(p.sidebar_bg))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_secondary))
                                        .child(tag),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("btn-overlay-close")
                            .p_1()
                            .rounded_md()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.provider_draft_dirty = false;
                                this.active_overlay = ActiveOverlay::None;
                                cx.notify();
                            }))
                            .child(icons::lucide(IconName::X, 14., p.text_secondary)),
                    ),
            )
    }

    /// Lightweight floating popover card without modal close header chrome (`D3`, `D10`, `#35`).
    /// Automatically clamps width to the viewport and scrolls smoothly whenever constrained by `max_h`.
    pub(in crate::ui) fn popover_card(&self, width: f32, p: NeutralPalette) -> Stateful<Div>
    {
        let win_w = f32::from(self.get_window_size().width).max(360.);
        let clamped_w = width.min((win_w - 24.).max(180.));
        div()
            .id("popover-card-scroll")
            .w(px(clamped_w))
            .max_h_full()
            .overflow_y_scroll()
            .p_2()
            .rounded_xl()
            .bg(rgb(p.popover_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1()
    }

    pub(in crate::ui) fn overlay_confirm(
        &self,
        title: &str,
        body: &str,
        p: NeutralPalette,
        on_confirm: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement
    {
        self.overlay_confirm_styled(title, body, true, p, on_confirm, cx)
    }

    pub(in crate::ui) fn overlay_confirm_styled(
        &self,
        title: &str,
        body: &str,
        danger: bool,
        p: NeutralPalette,
        on_confirm: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement
    {
        let lang = self.state.language;
        let confirm_btn: AnyElement = if danger {
            div()
                .id("btn-confirm-ok")
                .h_8()
                .px_3p5()
                .rounded_lg()
                .cursor_pointer()
                .bg(rgb(p.status_error))
                .hover(|s| s.opacity(0.9))
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(0xFFFFFF))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .on_click(on_confirm)
                .child(i18n::text(lang, "action.confirm"))
                .into_any_element()
        } else {
            self.primary_btn("btn-confirm-ok", i18n::text(lang, "action.confirm"), p, on_confirm).into_any_element()
        };
        self.modal_box(420., title, p, cx)
            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(body.to_owned()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(self.secondary_btn(
                        "btn-confirm-cancel",
                        i18n::text(lang, "action.cancel"),
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.state.provider_draft_dirty = false;
                            this.active_overlay = ActiveOverlay::None;
                            cx.notify();
                        }),
                    ))
                    .child(confirm_btn),
            )
    }

    pub(in crate::ui) fn menu_item(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        div()
            .id(id.into())
            .px_2p5()
            .py_1p5()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.hover_bg)))
            .text_sm()
            .text_color(rgb(p.text_primary))
            .on_click(on_click)
            .child(label.to_owned())
    }

    pub(in crate::ui) fn menu_item_icon(
        &self,
        id: impl Into<ElementId>,
        icon: IconName,
        label: &str,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        div()
            .id(id.into())
            .px_2p5()
            .py_1p5()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.hover_bg)))
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(rgb(p.text_primary))
            .on_click(on_click)
            .child(icons::lucide(icon, 14., p.text_secondary))
            .child(label.to_owned())
    }

    pub(in crate::ui) fn menu_item_danger_icon(
        &self,
        id: impl Into<ElementId>,
        icon: IconName,
        label: &str,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        div()
            .id(id.into())
            .px_2p5()
            .py_1p5()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.hover_bg)))
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(rgb(p.status_error))
            .on_click(on_click)
            .child(icons::lucide(icon, 14., p.status_error))
            .child(label.to_owned())
    }
}
