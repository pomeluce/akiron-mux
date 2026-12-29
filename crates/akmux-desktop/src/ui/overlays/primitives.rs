//! Shared overlay positioning, backdrop animations, modal chrome, popover cards, and menu item primitives.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

pub(in crate::ui) enum OverlayPlacement
{
    PopoverUp
    {
        anchor: String,
        width: f32,
    },
    PopoverDown
    {
        anchor: String,
        width: f32,
    },
    /// Anchored directly beside a sidebar `⋯` trigger; auto-flips upward near window bottom.
    PopoverContext
    {
        anchor: String,
        width: f32,
        estimated_height: f32,
    },
    CenteredModal,
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_overlay_positioned(&self, placement: OverlayPlacement, card: AnyElement, cx: &mut Context<Self>) -> AnyElement
    {
        let win = self.get_window_size();
        let win_w = f32::from(win.width).max(640.);
        let win_h = f32::from(win.height).max(480.);
        let reduce = self.state.preferences.effective_reduce_motion();
        let anim_key = SharedString::from(format!("ov-anim-{:?}", std::mem::discriminant(&self.active_overlay)));
        let (slide_px, dur_ms) = match &placement {
            OverlayPlacement::PopoverUp { .. } => (6.0_f32, 135u64),
            OverlayPlacement::PopoverDown { .. } | OverlayPlacement::PopoverContext { .. } => (-6.0_f32, 135u64),
            OverlayPlacement::CenteredModal => (10.0_f32, 155u64),
        };
        let animated_card: AnyElement = if reduce {
            card
        } else {
            div()
                .child(card)
                .with_animation(anim_key, Animation::new(Duration::from_millis(dur_ms)).with_easing(ease_out_cubic), move |el, delta| {
                    let offset = (1.0 - delta) * slide_px;
                    el.opacity(delta).mt(px(offset))
                })
                .into_any_element()
        };

        let popover_backdrop = |positioned: Stateful<Div>, cx: &mut Context<Self>| {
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
                    .child(positioned),
            )
            .into_any_element()
        };

        let anchored_stop = |left: f32, pos_y: f32, use_bottom: bool, content: AnyElement| {
            let base = div()
                .id("overlay-popover-stop")
                .absolute()
                .left(px(left))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(content);
            if use_bottom {
                base.bottom(px(pos_y))
            } else {
                base.top(px(pos_y))
            }
        };

        match placement {
            OverlayPlacement::PopoverUp { anchor, width } => {
                let (left, bottom) = match self.get_anchor_bounds(&anchor) {
                    Some(b) => {
                        let x = f32::from(b.origin.x).clamp(12., (win_w - width - 12.).max(12.));
                        let bot = (win_h - f32::from(b.origin.y) + 8.).clamp(48., (win_h - 80.).max(48.));
                        (x, bot)
                    }
                    None => (((win_w - width) * 0.5).max(12.), 112.),
                };
                popover_backdrop(anchored_stop(left, bottom, true, animated_card), cx)
            }
            OverlayPlacement::PopoverDown { anchor, width } => {
                let (left, top) = match self.get_anchor_bounds(&anchor) {
                    Some(b) => {
                        let x = f32::from(b.origin.x).clamp(12., (win_w - width - 12.).max(12.));
                        let y = (f32::from(b.origin.y) + f32::from(b.size.height) + 6.).clamp(12., (win_h - 140.).max(12.));
                        (x, y)
                    }
                    None => (260., 56.),
                };
                popover_backdrop(anchored_stop(left, top, false, animated_card), cx)
            }
            OverlayPlacement::PopoverContext { anchor, width, estimated_height } => {
                let (left, use_bottom, pos_y) = match self.get_anchor_bounds(&anchor) {
                    Some(b) => {
                        let right_x = f32::from(b.origin.x) + f32::from(b.size.width) + 6.;
                        let x = if right_x + width + 12. <= win_w {
                            right_x
                        } else {
                            (f32::from(b.origin.x) - width - 6.).max(12.)
                        };
                        let ay = f32::from(b.origin.y);
                        let ah = f32::from(b.size.height);
                        if ay + estimated_height + 16. > win_h {
                            let bot = (win_h - (ay + ah)).clamp(12., (win_h - 80.).max(12.));
                            (x, true, bot)
                        } else {
                            (x, false, ay.clamp(12., (win_h - 120.).max(12.)))
                        }
                    }
                    None => (268., false, 96.),
                };
                popover_backdrop(anchored_stop(left, pos_y, use_bottom, animated_card), cx)
            }
            OverlayPlacement::CenteredModal => deferred(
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
            .into_any_element(),
        }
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

    /// Lightweight floating popover card without modal close header chrome (`D3`, `D10`).
    pub(in crate::ui) fn popover_card(&self, width: f32, p: NeutralPalette) -> Div
    {
        div()
            .w(px(width))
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
