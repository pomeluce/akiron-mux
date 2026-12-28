//! Shared ChatGPT-style Settings UI primitives (cards, rows, buttons, dropdown triggers, toggles).

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn settings_section_heading(&self, title: &str, p: NeutralPalette) -> impl IntoElement
    {
        div()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(p.text_secondary))
            .px_1()
            .child(title.to_owned())
    }

    pub(in crate::ui) fn settings_card(&self, p: NeutralPalette) -> Div
    {
        div()
            .p_4()
            .rounded_2xl()
            .bg(rgb(p.card_bg))
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .flex_col()
            .gap_3p5()
    }

    pub(in crate::ui) fn setting_divider(&self, p: NeutralPalette) -> impl IntoElement
    {
        div().h(px(1.)).w_full().bg(rgb(p.border))
    }

    pub(in crate::ui) fn setting_row(&self, title: &str, subtitle: &str, control: impl IntoElement, p: NeutralPalette) -> impl IntoElement
    {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(title.to_owned()))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(subtitle.to_owned())),
            )
            .child(control)
    }

    /// ChatGPT-style neutral Secondary button (`#2`, `#17`, `#20`: matches `Input` `h_8()` height).
    pub(in crate::ui) fn secondary_btn(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        div()
            .id(id.into())
            .h_8()
            .px_3()
            .rounded_lg()
            .cursor_pointer()
            .flex_shrink_0()
            .bg(rgb(p.secondary_btn_bg))
            .border_1()
            .border_color(rgb(p.secondary_btn_border))
            .hover(move |s| s.bg(rgb(p.secondary_btn_hover)))
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.secondary_btn_fg))
            .on_click(on_click)
            .child(label.to_owned())
    }

    /// ChatGPT-style quiet neutral Primary button (`#2`, `#17`, `#20`: matches `Input` `h_8()` height).
    pub(in crate::ui) fn primary_btn(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        div()
            .id(id.into())
            .h_8()
            .px_3p5()
            .rounded_lg()
            .cursor_pointer()
            .flex_shrink_0()
            .bg(rgb(p.primary_btn_bg))
            .border_1()
            .border_color(rgb(p.border_strong))
            .hover(move |s| s.bg(rgb(p.primary_btn_hover)))
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(p.primary_btn_fg))
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .on_click(on_click)
            .child(label.to_owned())
    }

    /// Compact ChatGPT-style Dropdown select trigger anchored to `ActiveOverlay::SettingsDropdown` (`#21`, `#24`).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn dropdown_trigger(
        &self,
        id: impl Into<ElementId>,
        dropdown_key: &'static str,
        value_label: String,
        dot_rgb: Option<u32>,
        searchable: bool,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement
    {
        let anchor_key = format!("sdd-anchor-{dropdown_key}");
        let anchor_click = anchor_key.clone();
        let is_open = matches!(&self.active_overlay, ActiveOverlay::SettingsDropdown { key, .. } if key == dropdown_key);

        div()
            .id(id.into())
            .relative()
            .min_w(px(148.))
            .max_w(px(236.))
            .h_8()
            .px_2p5()
            .rounded_lg()
            .cursor_pointer()
            .bg(if is_open { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
            .border_1()
            .border_color(if is_open { rgb(p.accent_bg) } else { rgb(p.secondary_btn_border) })
            .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .on_click(cx.listener(move |this, _, window, cx| {
                let already = matches!(&this.active_overlay, ActiveOverlay::SettingsDropdown { key, .. } if key == dropdown_key);
                if already {
                    this.active_overlay = ActiveOverlay::None;
                } else {
                    if searchable {
                        let ph = crate::i18n::text(this.state.language, "set.app.font_search");
                        this.dropdown_filter_input.update(cx, |i, cx| {
                            i.set_placeholder(ph, window, cx);
                            i.set_value("", window, cx);
                            i.focus(window, cx);
                        });
                    }
                    this.active_overlay = ActiveOverlay::SettingsDropdown {
                        key: dropdown_key.to_owned(),
                        anchor_key: anchor_click.clone(),
                        searchable,
                    };
                }
                cx.notify();
            }))
            .child(self.anchor_tracker(anchor_key))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when_some(dot_rgb, |el, hex| el.child(div().w(px(9.)).h(px(9.)).rounded_full().flex_shrink_0().bg(rgb(hex))))
                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(rgb(p.secondary_btn_fg)).child(value_label)),
            )
            .child(lucide(IconName::ChevronDown, 13., p.text_secondary))
    }

    /// Quiet ChatGPT-style segmented/filter pill (`#16`, `#17`: vertically centered, neutral surface).
    pub(in crate::ui) fn seg_btn(
        &self,
        id: impl Into<ElementId>,
        label: &str,
        active: bool,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        div()
            .id(id.into())
            .h(px(28.))
            .px_2p5()
            .rounded_lg()
            .cursor_pointer()
            .border_1()
            .border_color(if active { rgb(p.border_strong) } else { rgb(p.border) })
            .bg(if active { rgb(p.active_bg) } else { rgb(p.secondary_btn_bg) })
            .hover(|s| if active { s.bg(rgb(p.active_bg)) } else { s.bg(rgb(p.hover_bg)) })
            .flex()
            .items_center()
            .justify_center()
            .text_color(if active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
            .text_xs()
            .font_weight(if active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
            .on_click(on_click)
            .child(label.to_owned())
    }

    /// ChatGPT Blue pill switch toggle with smooth animated knob glide (`#9`, `#22`).
    pub(in crate::ui) fn toggle_btn(
        &self,
        id: impl Into<ElementId>,
        on: bool,
        p: NeutralPalette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement
    {
        let elem_id: ElementId = id.into();
        let reduce = self.state.preferences.effective_reduce_motion();
        let knob_id = SharedString::from(format!("tg-knob-{elem_id}-{on}"));
        let knob: AnyElement = if reduce {
            div()
                .ml(px(if on { 18.0 } else { 0.0 }))
                .w(px(18.))
                .h(px(18.))
                .rounded_full()
                .bg(rgb(0xFFFFFF))
                .shadow_sm()
                .into_any_element()
        } else {
            div()
                .w(px(18.))
                .h(px(18.))
                .rounded_full()
                .bg(rgb(0xFFFFFF))
                .shadow_sm()
                .with_animation(knob_id, Animation::new(Duration::from_millis(130)).with_easing(ease_out_cubic), move |el, delta| {
                    let x = if on { delta * 18.0 } else { (1.0 - delta) * 18.0 };
                    el.ml(px(x))
                })
                .into_any_element()
        };

        div()
            .id(elem_id)
            .w(px(40.))
            .h(px(22.))
            .p(px(2.))
            .rounded_full()
            .cursor_pointer()
            .bg(if on { rgb(p.accent_bg) } else { rgb(p.border_strong) })
            .flex()
            .items_center()
            .on_click(on_click)
            .child(knob)
    }
}
