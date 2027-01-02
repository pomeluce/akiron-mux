//! Live GPUI Browser screencast/SHM viewport with mouse, wheel, keyboard, and element-picker forwarding (`IN-13`, `IN-14`, `IN-16`).

use akmux_protocol::{BrowserInputEvent, BrowserViewportPreset};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::input::map_gpui_key_to_cdp;
use crate::i18n;
use crate::state::SettingsSection;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_browser_viewport(&self, viewport: BrowserViewportPreset, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let bounds_slot = self.browser_canvas_bounds.clone();
        let bounds_tracker = canvas(
            move |bounds, _, _| {
                if let Ok(mut g) = bounds_slot.lock() {
                    *g = Some(bounds);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .id("browser-viewport-stage")
            .track_focus(&self.browser_focus_handle)
            .relative()
            .flex_1()
            .min_h(px(240.))
            .bg(rgb(p.canvas_bg))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .when(self.state.browser_pick_mode, |el| el.cursor(CursorStyle::Crosshair))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.state.browser_pick_mode && this.state.browser_hovered_element.is_some() {
                    this.clear_browser_hover_async(cx);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.browser_focus_handle.focus(window, cx);
                    let (vx, vy) = this.map_browser_event_point(ev.position, viewport).unwrap_or((120.0, 120.0));
                    if this.state.browser_pick_mode {
                        this.pick_browser_element_async(vx, vy, cx);
                    } else if this.state.browser_session.is_some() {
                        this.dispatch_browser_input_async(
                            BrowserInputEvent::MouseClick {
                                x: vx,
                                y: vy,
                                button: Some("left".into()),
                            },
                            cx,
                        );
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if this.state.browser_session.is_none() {
                    return;
                }
                if let Some((vx, vy)) = this.map_browser_event_point(ev.position, viewport) {
                    if this.state.browser_pick_mode {
                        if this.browser_hover_in_flight {
                            this.browser_hover_pending_pt = Some((vx, vy));
                        } else if this.last_browser_hover_at.is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(45)) {
                            this.schedule_browser_hover(vx, vy, cx);
                        }
                    } else if ev.pressed_button.is_some() {
                        this.dispatch_browser_input_async(BrowserInputEvent::MouseMove { x: vx, y: vy }, cx);
                        cx.notify();
                    }
                }
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if this.state.browser_session.is_none() || ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform || ev.keystroke.modifiers.alt {
                    return;
                }
                if let Some(cdp_key) = map_gpui_key_to_cdp(&ev.keystroke.key) {
                    if cdp_key == "Space" {
                        this.dispatch_browser_input_async(
                            BrowserInputEvent::KeyDown {
                                key: " ".into(),
                                text: Some(" ".into()),
                            },
                            cx,
                        );
                    } else {
                        this.dispatch_browser_input_async(BrowserInputEvent::KeyDown { key: cdp_key.into(), text: None }, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if let Some(ch) = ev.keystroke.key_char.as_deref() {
                    if !ch.is_empty() && !ch.chars().all(|c| c.is_control()) {
                        this.dispatch_browser_input_async(BrowserInputEvent::InsertText { text: ch.to_owned() }, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }
            }))
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                if this.state.browser_session.is_some() {
                    let (vx, vy) = this.map_browser_event_point(ev.position, viewport).unwrap_or((0.0, 0.0));
                    let delta = ev.delta.pixel_delta(px(24.));
                    this.dispatch_browser_input_async(
                        BrowserInputEvent::MouseWheel {
                            x: vx,
                            y: vy,
                            delta_x: f64::from(f32::from(delta.x)),
                            delta_y: -f64::from(f32::from(delta.y)),
                        },
                        cx,
                    );
                    cx.notify();
                }
            }))
            .child(bounds_tracker)
            .child(if let Some(arc_img) = self.cached_browser_render_image.clone() {
                let fit = if viewport == BrowserViewportPreset::Auto { ObjectFit::Fill } else { ObjectFit::Contain };
                img(arc_img).size_full().object_fit(fit).into_any_element()
            } else if !self.state.host_workspace_settings.browser_runtime_enabled
                || self.state.browser_runtime_status.downloading
                || (!self.state.browser_runtime_status.installed && self.state.browser_runtime_status.error.is_some())
            {
                let rt = &self.state.browser_runtime_status;
                let rt_err = rt.error.as_deref().map(|e| i18n::format_error_message(e, lang));
                let dl_heading = match (lang, rt.progress_pct) {
                    (i18n::Language::ZhCn, 0..=74) => format!("正在下载内置 Chromium (CEF)… {}%", rt.progress_pct),
                    (i18n::Language::ZhCn, 75..=79) => format!("正在校验安装包完整性… {}%", rt.progress_pct),
                    (i18n::Language::ZhCn, 80..=91) => format!("正在解压 Chromium 运行时… {}%", rt.progress_pct),
                    (i18n::Language::ZhCn, _) => format!("正在初始化运行环境… {}%", rt.progress_pct),
                    (i18n::Language::English, 0..=74) => format!("Downloading Embedded Chromium (CEF)… {}%", rt.progress_pct),
                    (i18n::Language::English, 75..=79) => format!("Verifying package integrity… {}%", rt.progress_pct),
                    (i18n::Language::English, 80..=91) => format!("Extracting Chromium runtime… {}%", rt.progress_pct),
                    (i18n::Language::English, _) => format!("Initializing runtime environment… {}%", rt.progress_pct),
                };
                div()
                    .p_6()
                    .max_w(px(360.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(lucide(
                        if rt_err.is_some() && !rt.downloading { IconName::TriangleAlert } else { IconName::Globe },
                        26.,
                        if rt_err.is_some() && !rt.downloading { p.status_error } else { p.text_secondary },
                    ))
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(if rt.downloading {
                        dl_heading
                    } else if rt_err.is_some() {
                        match lang {
                            i18n::Language::ZhCn => "内置 Chromium 下载失败".into(),
                            i18n::Language::English => "Embedded Chromium Download Failed".into(),
                        }
                    } else {
                        match lang {
                            i18n::Language::ZhCn => "内置浏览器尚未启用".into(),
                            i18n::Language::English => "Built-in Browser is Disabled".into(),
                        }
                    }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(if rt_err.is_some() && !rt.downloading { rgb(p.status_error) } else { rgb(p.text_secondary) })
                            .text_center()
                            .child(if let Some(err_msg) = rt_err.filter(|_| !rt.downloading) {
                                err_msg
                            } else {
                                match lang {
                                    i18n::Language::ZhCn => "为保持安装包轻量，内置完整 Chromium（CEF Chrome Runtime）仅在开启后按需下载，原生支持 Chrome 扩展与 60 FPS 渲染。",
                                    i18n::Language::English => {
                                        "To keep AkironMux lightweight, Embedded Chromium (CEF Chrome Runtime) is downloaded on demand when enabled, with native Chrome extensions and 60 FPS rendering."
                                    }
                                }
                                .to_owned()
                            }),
                    )
                    .when(rt.downloading, |el| {
                        let pct = f32::from(rt.progress_pct.clamp(5, 100));
                        el.child(
                            div()
                                .w(px(220.))
                                .h(px(6.))
                                .rounded_full()
                                .bg(rgb(p.active_bg))
                                .overflow_hidden()
                                .child(div().h_full().w(relative(pct / 100.0)).rounded_full().bg(rgb(p.accent_bg))),
                        )
                    })
                    .when(!rt.downloading, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("btn-brw-enable-download")
                                        .h(px(32.))
                                        .px_3()
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .bg(rgb(p.secondary_btn_bg))
                                        .border_1()
                                        .border_color(rgb(p.secondary_btn_border))
                                        .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.secondary_btn_fg))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let _ = this.state.download_browser_runtime();
                                            cx.notify();
                                        }))
                                        .child(match lang {
                                            i18n::Language::ZhCn => "启用并下载内置 Chromium (CEF)",
                                            i18n::Language::English => "Enable & Download Chromium (CEF)",
                                        }),
                                )
                                .child(
                                    div()
                                        .id("btn-brw-open-set")
                                        .h(px(32.))
                                        .px_3()
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .bg(rgb(p.canvas_bg))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .hover(|s| s.bg(rgb(p.hover_bg)))
                                        .text_xs()
                                        .text_color(rgb(p.text_primary))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state.open_settings(Some(SettingsSection::Browser));
                                            cx.notify();
                                        }))
                                        .child(i18n::text(lang, "browser.settings")),
                                ),
                        )
                    })
                    .into_any_element()
            } else {
                let mut quick_row = div().flex().flex_wrap().justify_center().gap_1p5();
                for port in [3000u16, 5173, 8080] {
                    let url = format!("http://127.0.0.1:{port}");
                    let url_lbl = format!("localhost:{port}");
                    quick_row = quick_row.child(
                        div()
                            .id(SharedString::from(format!("brw-quick-{port}")))
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .cursor_pointer()
                            .bg(rgb(p.sidebar_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .hover(|s| s.bg(rgb(p.hover_bg)))
                            .text_xs()
                            .text_color(rgb(p.text_primary))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.browser_url_input.update(cx, |i, cx| i.set_value(url.clone(), window, cx));
                                let _ = this.state.navigate_browser(url.clone());
                                cx.notify();
                            }))
                            .child(url_lbl),
                    );
                }
                div()
                    .p_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(lucide(IconName::Globe, 24., p.text_secondary))
                    .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "inspector.browser_ready")))
                    .child(quick_row)
                    .child(
                        div()
                            .id("btn-brw-chromium-settings")
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .hover(|s| s.text_color(rgb(p.text_primary)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.open_settings(Some(SettingsSection::Browser));
                                cx.notify();
                            }))
                            .child(i18n::text(lang, "browser.config_chromium")),
                    )
                    .into_any_element()
            })
            .when_some(self.render_browser_pick_overlay(viewport, p), |el, ov| el.child(ov))
    }
}
