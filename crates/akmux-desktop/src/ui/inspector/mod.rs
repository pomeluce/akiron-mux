//! ChatGPT / Codex Desktop-style Multi-Tab Right Sidebar (`2a`–`2g`, `#6`, `D8`).
//!
//! Structure:
//! - Left-edge 6px drag-to-resize sash (`320px`–`960px`, persisted; double-click resets to `560px`)
//! - Top multi-tab bar: dynamic tabs (`Home`, `Browser`, `Files`, `SideChat`, `Changes`, `Terminal`) + right-click & `⋯` tab menu + `+` New Tab button
//! - `Home` tab (`home.rs`), `Browser` (`browser/`), `Files` (`files/`), `SideChat` (`side_chat.rs`), `Changes` (`diff/`), `Terminal` (`terminal.rs`).

mod browser;
mod diff;
pub(super) mod files;
mod home;
mod side_chat;
mod terminal;

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::animation::ease_out_cubic;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::state::{RightSidebarTab, RightTabKind};
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::window_chrome::{render_window_controls, uses_custom_window_controls, window_drag_spacer};
use crate::ui::{ActiveOverlay, AkironMuxApp};

fn icon_for_right_tab(kind: &RightTabKind) -> IconName
{
    match kind {
        RightTabKind::Home => IconName::Search,
        RightTabKind::Browser { .. } => IconName::Globe,
        RightTabKind::Files => IconName::Folder,
        RightTabKind::SideChat { .. } => IconName::MessageSquare,
        RightTabKind::Changes => IconName::Diff,
        RightTabKind::Terminal { .. } => IconName::SquareTerminal,
    }
}

impl AkironMuxApp
{
    pub(super) fn render_inspector(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let width_px = self.state.inspector_width_px.clamp(320.0, 960.0);
        let is_wide = width_px >= 640.0;

        // Left-edge drag-to-resize sash (`D8`)
        let resize_sash = div()
            .id("inspector-resize-handle")
            .w(px(6.))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .bg(if self.dragging_inspector { rgb(p.border_strong) } else { rgb(p.sidebar_bg) })
            .hover(|s| s.bg(rgb(p.border_strong)))
            .border_l_1()
            .border_color(rgb(p.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count >= 2 {
                        this.state.set_inspector_width(560.0);
                        this.state.commit_inspector_width();
                        this.dragging_inspector = false;
                    } else {
                        this.dragging_inspector = true;
                    }
                    cx.notify();
                }),
            );

        // Top Multi-Tab Strip (`2a`, `#6` right-click tab context menu)
        let active_id = self.state.active_right_tab_id.as_deref();
        let mut tab_strip = div().id("right-tab-strip").min_w_0().overflow_x_scroll().flex().items_center().gap_1();

        for tab in &self.state.right_tabs {
            let is_active = active_id == Some(tab.id.as_str());
            let tid_sel = tab.id.clone();
            let tid_ctx = tab.id.clone();
            let tid_close = tab.id.clone();
            let anchor_key = format!("rtab-anchor-{}", tab.id);
            let anchor_ctx = anchor_key.clone();
            let icon = icon_for_right_tab(&tab.kind);
            let title = if tab.title.trim().is_empty() {
                self.state.right_tab_default_title(&tab.kind)
            } else {
                tab.title.clone()
            };

            tab_strip = tab_strip.child(
                div()
                    .relative()
                    .h(px(30.))
                    .px_2()
                    .rounded_lg()
                    .max_w(px(164.))
                    .flex_shrink_0()
                    .bg(if is_active { rgb(p.active_bg) } else { rgb(p.sidebar_bg) })
                    .border_1()
                    .border_color(if is_active { rgb(p.border_strong) } else { rgb(p.sidebar_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, _, cx| {
                            this.active_overlay = ActiveOverlay::RightTabMenu {
                                tab_id: tid_ctx.clone(),
                                anchor_key: anchor_ctx.clone(),
                            };
                            cx.notify();
                        }),
                    )
                    .child(self.anchor_tracker(anchor_key))
                    .child(
                        div()
                            .id(SharedString::from(format!("rtab-sel-{tid_sel}")))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.state.select_right_tab(&tid_sel);
                                this.ensure_active_terminal_spawned(window, cx);
                                this.sync_browser_url_input_from_state(window, cx);
                                cx.notify();
                            }))
                            .child(lucide(icon, 13., if is_active { p.text_primary } else { p.text_secondary }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_weight(if is_active { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                    .text_color(if is_active { rgb(p.text_primary) } else { rgb(p.text_secondary) })
                                    .truncate()
                                    .child(title),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("rtab-close-{tid_close}")))
                            .p_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.active_bg)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let _ = this.state.close_right_tab(&tid_close);
                                this.sync_browser_url_input_from_state(window, cx);
                                cx.notify();
                            }))
                            .child(lucide(IconName::X, 11., p.text_secondary)),
                    ),
            );
        }

        tab_strip = tab_strip.child(
            div()
                .id("btn-right-new-tab")
                .w(px(26.))
                .h(px(26.))
                .rounded_lg()
                .flex_shrink_0()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.hover_bg)))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.state.new_right_tab_home();
                    this.right_search_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    cx.notify();
                }))
                .child(lucide(IconName::Plus, 14., p.text_secondary)),
        );

        let show_win_controls = uses_custom_window_controls(self.state.preferences.window_titlebar_style);
        let active_tab_id_for_menu = self.state.active_right_tab_id.clone().or_else(|| self.state.right_tabs.first().map(|t| t.id.clone()));
        let top_bar = div()
            .h(px(48.))
            .pl_2p5()
            .when(!show_win_controls, |el| el.pr_2p5())
            .border_b_1()
            .border_color(rgb(p.border))
            .flex()
            .items_center()
            .gap_1p5()
            .child(tab_strip)
            .child(window_drag_spacer("drag-inspector-header"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .when(show_win_controls, |el| el.pr_1())
                    .when_some(active_tab_id_for_menu, |el, tid_menu| {
                        el.child(
                            div()
                                .id("btn-right-tab-menu")
                                .relative()
                                .w(px(26.))
                                .h(px(26.))
                                .rounded_lg()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.hover_bg)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_overlay = match &this.active_overlay {
                                        ActiveOverlay::RightTabMenu { .. } => ActiveOverlay::None,
                                        _ => ActiveOverlay::RightTabMenu {
                                            tab_id: tid_menu.clone(),
                                            anchor_key: "right-tab-more".into(),
                                        },
                                    };
                                    cx.notify();
                                }))
                                .child(self.anchor_tracker("right-tab-more"))
                                .child(lucide(IconName::Ellipsis, 14., p.text_secondary)),
                        )
                    })
                    .child(
                        div()
                            .id("btn-resize-inspector")
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_lg()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let next = if is_wide { 500.0 } else { 760.0 };
                                this.state.set_inspector_width(next);
                                this.state.commit_inspector_width();
                                cx.notify();
                            }))
                            .child(lucide(if is_wide { IconName::ArrowRight } else { IconName::ArrowLeft }, 13., p.text_secondary)),
                    )
                    .child(
                        div()
                            .id("btn-close-inspector")
                            .w(px(26.))
                            .h(px(26.))
                            .rounded_lg()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.inspector_open = false;
                                cx.notify();
                            }))
                            .child(lucide(IconName::X, 14., p.text_secondary)),
                    ),
            )
            .when(show_win_controls, |el| el.child(render_window_controls(self.is_window_maximized, p, cx)));

        let active_tab: Option<RightSidebarTab> = self.state.active_right_tab().cloned();
        let tab_body_raw: AnyElement = match active_tab.as_ref().map(|t| &t.kind) {
            None | Some(RightTabKind::Home) => self.render_right_home_tab(p, cx).into_any_element(),
            Some(RightTabKind::Browser { .. }) => self.render_browser_inspector(p, cx).into_any_element(),
            Some(RightTabKind::Files) => self.render_files_inspector(p, cx).into_any_element(),
            Some(RightTabKind::SideChat { .. }) => self.render_side_chat_inspector(p, cx).into_any_element(),
            Some(RightTabKind::Changes) => self.render_diff_inspector(p, cx).into_any_element(),
            Some(RightTabKind::Terminal { pty_id }) => self.render_terminal_inspector(pty_id, p, cx).into_any_element(),
        };
        let reduce = self.state.preferences.effective_reduce_motion();
        let tab_anim_key = SharedString::from(format!(
            "rtab-body-{}-{:?}",
            active_tab.as_ref().map(|t| t.id.as_str()).unwrap_or("home"),
            std::mem::discriminant(active_tab.as_ref().map(|t| &t.kind).unwrap_or(&RightTabKind::Home))
        ));
        let tab_body: AnyElement = if reduce {
            tab_body_raw
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(tab_body_raw)
                .with_animation(tab_anim_key, Animation::new(Duration::from_millis(135)).with_easing(ease_out_cubic), |el, delta| {
                    el.opacity(0.4 + 0.6 * delta)
                })
                .into_any_element()
        };

        let body = div().flex_1().min_w_0().h_full().flex().flex_col().child(top_bar).child(tab_body);
        div().w(px(width_px)).h_full().bg(rgb(p.sidebar_bg)).flex().child(resize_sash).child(body)
    }
}
