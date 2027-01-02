//! ChatGPT-style Built-in Browser inside Right Sidebar (`2b`, `A1`, `IN-10`~`IN-16`):
//! - Toolbar: Back, Forward, Reload, Pick Element ("指向网页元素以提问或请求修改"), Address/Search bar,
//!   Extensions button (`Puzzle`), More Options (`⋮` with all 11 ChatGPT items)
//! - Inline Find-in-Page bar, toggleable Device Toolbar (Desktop/Tablet/Mobile + Zoom + Take Control + Console),
//!   live GPUI screencast viewport with mouse/wheel/keyboard forwarding, and Console / Downloads / History drawers.

mod drawers;
mod input;
mod pick_overlay;
mod toolbar;
mod viewport;

use akmux_protocol::{BrowserResizeViewportParams, BrowserViewportPreset, RpcRequest};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(crate) fn sync_browser_url_input_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>)
    {
        let resolved_url = self
            .state
            .browser_session
            .as_ref()
            .and_then(|s| s.tabs.iter().find(|t| t.active).or_else(|| s.tabs.first()))
            .map(|t| t.url.clone())
            .filter(|u| !u.is_empty() && u != "about:blank")
            .or_else(|| {
                self.state.active_right_tab().and_then(|tab| match &tab.kind {
                    crate::state::RightTabKind::Browser { url, .. } if !url.trim().is_empty() && url != "about:blank" => Some(url.clone()),
                    _ => None,
                })
            });
        match resolved_url {
            Some(url) => {
                if self.last_synced_browser_url != url {
                    self.last_synced_browser_url = url.clone();
                    self.browser_url_input.update(cx, |i, cx| i.set_value(url, window, cx));
                }
            }
            None => {
                if !self.last_synced_browser_url.is_empty() {
                    self.last_synced_browser_url.clear();
                    self.browser_url_input.update(cx, |i, cx| i.set_value("", window, cx));
                }
            }
        }
    }

    pub(crate) fn sync_browser_viewport_to_canvas(&mut self, cx: &mut Context<Self>)
    {
        let Some(sess) = self.state.browser_session.as_ref() else {
            self.last_browser_viewport_px = None;
            return;
        };
        if sess.viewport != BrowserViewportPreset::Auto {
            return;
        }
        let Some(bounds) = self.browser_canvas_bounds.lock().ok().and_then(|g| *g) else {
            return;
        };
        let w = (f32::from(bounds.size.width).round() as u32).clamp(320, 2560);
        let h = (f32::from(bounds.size.height).round() as u32).clamp(240, 2160);
        if let Some((pw, ph)) = self.last_browser_viewport_px {
            if w.abs_diff(pw) <= 8 && h.abs_diff(ph) <= 8 {
                return;
            }
        }
        self.last_browser_viewport_px = Some((w, h));
        let Some(client) = self.state.active_client() else {
            return;
        };
        let sid = sess.session_id.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = client.call(RpcRequest::BrowserResizeViewport(BrowserResizeViewportParams {
                    session_id: sid,
                    width: w,
                    height: h,
                }));
            })
            .detach();
    }

    pub(in crate::ui) fn render_browser_inspector(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let viewport = self.state.browser_session.as_ref().map(|s| s.viewport).unwrap_or(BrowserViewportPreset::Auto);
        let nav_bar = self.render_browser_nav_bar(p, cx);
        let cws_banner = self.render_browser_cws_banner(p, cx);
        let find_bar = self.render_browser_find_bar(p, cx);
        let device_bar = self.render_browser_device_bar(viewport, p, cx);
        let viewport_stage = self.render_browser_viewport(viewport, p, cx);
        let bottom_drawer = self.render_browser_drawer(p, cx);

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(nav_bar)
            .when_some(cws_banner, |el, cb| el.child(cb))
            .when_some(find_bar, |el, fb| el.child(fb))
            .when_some(device_bar, |el, db| el.child(db))
            .child(viewport_stage)
            .when_some(bottom_drawer, |el, dr| el.child(dr))
    }

    /// Inline Chrome Web Store one-click Install Banner when viewing an extension page (`#12`).
    pub(in crate::ui) fn render_browser_cws_banner(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Option<AnyElement>
    {
        let lang = self.state.language;
        let active_url = self
            .state
            .browser_session
            .as_ref()
            .and_then(|s| s.tabs.iter().find(|t| t.active).or_else(|| s.tabs.first()))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let is_cws_detail = active_url.contains("chromewebstore.google.com/detail/") || active_url.contains("chrome.google.com/webstore/detail/");
        if !is_cws_detail {
            return None;
        }
        let install_url = active_url;
        Some(
            div()
                .px_3()
                .py_2()
                .bg(rgb(p.sidebar_bg))
                .border_b_1()
                .border_color(rgb(p.border))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().flex().items_center().gap_2().min_w_0().child(lucide(IconName::Puzzle, 14., p.accent_bg)).child(
                    div().text_xs().text_color(rgb(p.text_primary)).truncate().child(match lang {
                        i18n::Language::ZhCn => "检测到 Chrome 网上应用商店扩展程序，可直接安装到内置浏览器",
                        i18n::Language::English => "Chrome Web Store extension detected — install directly into Built-in Browser",
                    }),
                ))
                .child(
                    div()
                        .id("btn-brw-cws-install")
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .cursor_pointer()
                        .bg(rgb(p.primary_btn_bg))
                        .text_color(rgb(p.primary_btn_fg))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .flex_shrink_0()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let _ = this.state.install_browser_extension(install_url.clone());
                            this.sync_browser_url_input_from_state(window, cx);
                            cx.notify();
                        }))
                        .child(match lang {
                            i18n::Language::ZhCn => "安装扩展",
                            i18n::Language::English => "Install Extension",
                        }),
                )
                .into_any_element(),
        )
    }
}
