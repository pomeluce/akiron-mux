//! Built-in Browser navigation bar, inline Find-in-Page bar, and Device Toolbar (`2b`, `#10`).

use akmux_protocol::BrowserViewportPreset;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// ChatGPT Browser Main Toolbar (`2b`):
    /// [←] [→] [↻] [Pick Element] [  Address / Search bar  ] [Extensions] [⋮ More]
    pub(in crate::ui) fn render_browser_nav_bar(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        div()
            .px_2p5()
            .py_2()
            .bg(rgb(p.canvas_bg))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("btn-brw-back")
                    .w(px(28.))
                    .h(px(28.))
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.spawn_browser_nav_action_async(crate::ui::host_dispatch::BrowserNavAction::Back, cx);
                        cx.notify();
                    }))
                    .child(lucide(IconName::ArrowLeft, 14., p.text_primary)),
            )
            .child(
                div()
                    .id("btn-brw-fwd")
                    .w(px(28.))
                    .h(px(28.))
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.spawn_browser_nav_action_async(crate::ui::host_dispatch::BrowserNavAction::Forward, cx);
                        cx.notify();
                    }))
                    .child(lucide(IconName::ArrowRight, 14., p.text_primary)),
            )
            .child(
                div()
                    .id("btn-brw-reload")
                    .w(px(28.))
                    .h(px(28.))
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.spawn_browser_nav_action_async(crate::ui::host_dispatch::BrowserNavAction::Reload, cx);
                        cx.notify();
                    }))
                    .child(lucide(IconName::RotateCw, 14., p.text_primary)),
            )
            // Pick Element button ("指向网页元素以提问或请求修改")
            .child(
                div()
                    .id("btn-browser-pick-mode")
                    .w(px(28.))
                    .h(px(28.))
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if self.state.browser_pick_mode { rgb(p.primary_btn_bg) } else { rgb(p.canvas_bg) })
                    .border_1()
                    .border_color(if self.state.browser_pick_mode { rgb(p.primary_btn_bg) } else { rgb(p.canvas_bg) })
                    .hover(|s| s.bg(if self.state.browser_pick_mode { rgb(p.primary_btn_bg) } else { rgb(p.hover_bg) }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.browser_pick_mode = !this.state.browser_pick_mode;
                        if this.state.browser_pick_mode {
                            this.state.browser_last_picked_element = None;
                            this.state.push_toast(ToastLevel::Info, i18n::text(this.state.language, "browser.pick_tooltip"));
                        } else {
                            this.clear_browser_hover_async(cx);
                        }
                        cx.notify();
                    }))
                    .child(lucide(
                        IconName::MousePointerClick,
                        14.,
                        if self.state.browser_pick_mode { p.primary_btn_fg } else { p.text_primary },
                    )),
            )
            // Address / Search Pill
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(lucide(IconName::Globe, 13., p.text_secondary))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.browser_url_input).bordered(false).appearance(false))),
            )
            // Extensions Button (`Puzzle`)
            .child(
                div()
                    .id("btn-browser-extensions")
                    .relative()
                    .w(px(28.))
                    .h(px(28.))
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if self.active_overlay == ActiveOverlay::BrowserExtensionsMenu {
                        rgb(p.active_bg)
                    } else {
                        rgb(p.canvas_bg)
                    })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.active_overlay == ActiveOverlay::BrowserExtensionsMenu {
                            this.active_overlay = ActiveOverlay::None;
                        } else {
                            let _ = this.state.refresh_browser_extensions();
                            this.active_overlay = ActiveOverlay::BrowserExtensionsMenu;
                        }
                        cx.notify();
                    }))
                    .child(self.anchor_tracker("browser-extensions"))
                    .child(lucide(IconName::Puzzle, 14., p.text_primary)),
            )
            // More Options (`⋮` `EllipsisVertical`)
            .child(
                div()
                    .id("btn-browser-more")
                    .relative()
                    .w(px(28.))
                    .h(px(28.))
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if self.active_overlay == ActiveOverlay::BrowserMoreMenu {
                        rgb(p.active_bg)
                    } else {
                        rgb(p.canvas_bg)
                    })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_overlay = if this.active_overlay == ActiveOverlay::BrowserMoreMenu {
                            ActiveOverlay::None
                        } else {
                            ActiveOverlay::BrowserMoreMenu
                        };
                        cx.notify();
                    }))
                    .child(self.anchor_tracker("browser-more"))
                    .child(lucide(IconName::EllipsisVertical, 14., p.text_primary)),
            )
    }

    /// Optional inline Find-in-Page Bar (`2b`).
    pub(in crate::ui) fn render_browser_find_bar(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        if !self.state.browser_find_open {
            return None;
        }
        Some(
            div()
                .px_3()
                .py_1p5()
                .bg(rgb(p.sidebar_bg))
                .border_b_1()
                .border_color(rgb(p.border))
                .flex()
                .items_center()
                .gap_2()
                .child(lucide(IconName::Search, 13., p.text_secondary))
                .child(div().flex_1().min_w_0().child(Input::new(&self.browser_find_input)))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(p.text_secondary))
                        .child(format!("{}/{}", self.state.browser_find_active, self.state.browser_find_total)),
                )
                .child(
                    div()
                        .id("btn-brw-find-prev")
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let q = this.browser_find_input.read(cx).value().to_string();
                            let _ = this.state.browser_find_in_page(q, false);
                            cx.notify();
                        }))
                        .child(lucide(IconName::ArrowUp, 12., p.text_primary)),
                )
                .child(
                    div()
                        .id("btn-brw-find-next")
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let q = this.browser_find_input.read(cx).value().to_string();
                            let _ = this.state.browser_find_in_page(q, true);
                            cx.notify();
                        }))
                        .child(lucide(IconName::ArrowDown, 12., p.text_primary)),
                )
                .child(
                    div()
                        .id("btn-brw-find-close")
                        .p_1()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.browser_find_open = false;
                            let _ = this.state.browser_find_in_page(String::new(), true);
                            cx.notify();
                        }))
                        .child(lucide(IconName::X, 12., p.text_secondary)),
                )
                .into_any_element(),
        )
    }

    /// Optional Device Toolbar & Pick-Element status bar (`#5`, `#10`): NEVER shown by default or on network/console errors;
    /// only appears when user enables "设备工具栏", activates Pick Element mode, or has a recent picked-element confirmation.
    pub(in crate::ui) fn render_browser_device_bar(&self, viewport: BrowserViewportPreset, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let last_picked = self.state.browser_last_picked_element.as_ref().map(|(el, _)| el.selector.clone());
        if !self.state.browser_device_toolbar_open && !self.state.browser_pick_mode && last_picked.is_none() {
            return None;
        }
        let lang = self.state.language;
        let hovered_sel = self.state.browser_hovered_element.as_ref().map(|h| h.selector.clone());
        Some(
            div()
                .px_2p5()
                .py_1p5()
                .border_b_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.sidebar_bg))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .when(self.state.browser_device_toolbar_open, |el| {
                            el.child(self.viewport_pill(
                                "vp-auto",
                                IconName::Maximize2,
                                i18n::text(lang, "browser.vp_auto"),
                                BrowserViewportPreset::Auto,
                                viewport,
                                p,
                                cx,
                            ))
                            .child(self.viewport_pill(
                                "vp-desk",
                                IconName::Monitor,
                                i18n::text(lang, "browser.vp_desktop"),
                                BrowserViewportPreset::Desktop,
                                viewport,
                                p,
                                cx,
                            ))
                            .child(self.viewport_pill(
                                "vp-tab",
                                IconName::Tablet,
                                i18n::text(lang, "browser.vp_tablet"),
                                BrowserViewportPreset::Tablet,
                                viewport,
                                p,
                                cx,
                            ))
                            .child(self.viewport_pill(
                                "vp-mob",
                                IconName::Smartphone,
                                i18n::text(lang, "browser.vp_mobile"),
                                BrowserViewportPreset::Mobile,
                                viewport,
                                p,
                                cx,
                            ))
                            .child(
                                div()
                                    .px_1p5()
                                    .text_xs()
                                    .text_color(rgb(p.text_secondary))
                                    .child(format!("{}%", self.state.browser_zoom_pct)),
                            )
                        })
                        .when(self.state.browser_pick_mode, |el| {
                            let label = match hovered_sel {
                                Some(sel) => format!("{sel} · {}", i18n::pick(lang, "点击选中并附加到对话", "Click to attach to chat")),
                                None => i18n::text(lang, "browser.pick_tooltip").to_owned(),
                            };
                            el.child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(rgb(p.active_bg))
                                    .border_1()
                                    .border_color(rgb(p.accent_bg))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .text_color(rgb(p.text_primary))
                                    .child(lucide(IconName::Crosshair, 12., p.accent_bg))
                                    .child(div().max_w(px(280.)).truncate().child(label)),
                            )
                            .child(
                                div()
                                    .id("btn-brw-pick-exit")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(p.secondary_btn_bg))
                                    .border_1()
                                    .border_color(rgb(p.secondary_btn_border))
                                    .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                    .text_xs()
                                    .text_color(rgb(p.secondary_btn_fg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.browser_pick_mode = false;
                                        this.clear_browser_hover_async(cx);
                                        cx.notify();
                                    }))
                                    .child(i18n::pick(lang, "退出选择", "Exit Pick")),
                            )
                        })
                        .when(!self.state.browser_pick_mode && last_picked.is_some(), |el| {
                            let sel = last_picked.unwrap_or_default();
                            el.child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(rgb(p.active_bg))
                                    .border_1()
                                    .border_color(rgb(p.status_ok))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .text_color(rgb(p.text_primary))
                                    .child(lucide(IconName::Check, 12., p.status_ok))
                                    .child(div().max_w(px(260.)).truncate().child(match lang {
                                        i18n::Language::ZhCn => format!("已选中 {sel}（已附加到对话）"),
                                        i18n::Language::English => format!("Selected {sel} (attached to chat)"),
                                    })),
                            )
                            .child(
                                div()
                                    .id("btn-brw-pick-again")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(rgb(p.secondary_btn_bg))
                                    .border_1()
                                    .border_color(rgb(p.secondary_btn_border))
                                    .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                    .text_xs()
                                    .text_color(rgb(p.secondary_btn_fg))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.browser_last_picked_element = None;
                                        this.state.browser_pick_mode = true;
                                        cx.notify();
                                    }))
                                    .child(i18n::pick(lang, "继续选择", "Pick Another")),
                            )
                            .child(
                                div()
                                    .id("btn-brw-pick-dismiss")
                                    .p_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.browser_last_picked_element = None;
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::X, 12., p.text_secondary)),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn viewport_pill(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        preset: BrowserViewportPreset,
        current: BrowserViewportPreset,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement
    {
        let active = preset == current;
        div()
            .id(id)
            .px_2()
            .py_0p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if active { rgb(p.active_bg) } else { rgb(p.canvas_bg) })
            .border_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(if active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
            .on_click(cx.listener(move |this, _, _, cx| {
                let _ = this.state.set_browser_viewport(preset);
                cx.notify();
            }))
            .child(lucide(icon, 12., if active { p.text_primary } else { p.text_secondary }))
            .child(label)
    }
}
