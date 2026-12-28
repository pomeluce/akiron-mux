//! Settings → Browser: Embedded Chromium (CEF 158) Engine card and Advanced / Developer Mode card (`#7`, `#9`, `#12`).

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::format_disk_bytes;
use crate::i18n::{self, Language};
use crate::state::ToastLevel;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_browser_runtime_card(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;
        let rt = &self.state.browser_runtime_status;
        let is_managed_cef = rt.source.as_deref() == Some("managed_cef");
        let rt_error_text = rt.error.as_deref().map(|err| i18n::format_error_message(err, lang));
        let rt_stage_text = |pct: u8| match (lang, pct) {
            (Language::ZhCn, 0..=74) => format!("正在下载内置独立 Chromium (CEF 158)… {pct}%"),
            (Language::ZhCn, 75..=79) => format!("正在校验安装包完整性… {pct}%"),
            (Language::ZhCn, 80..=91) => format!("正在解压 Chromium 运行时（约 1.5 GB）… {pct}%"),
            (Language::ZhCn, _) => format!("正在初始化运行环境… {pct}%"),
            (Language::English, 0..=74) => format!("Downloading Embedded Chromium (CEF 158)… {pct}%"),
            (Language::English, 75..=79) => format!("Verifying package integrity… {pct}%"),
            (Language::English, 80..=91) => format!("Extracting Chromium runtime (~1.5 GB)… {pct}%"),
            (Language::English, _) => format!("Initializing runtime environment… {pct}%"),
        };
        let rt_status_desc = if rt.downloading {
            rt_stage_text(rt.progress_pct)
        } else if rt_error_text.is_some() {
            match lang {
                Language::ZhCn => "下载或初始化未完成，请查看下方错误信息并重试".into(),
                Language::English => "Download or setup did not complete — see details below and retry".into(),
            }
        } else if rt.installed {
            let ver = rt.version.as_deref().unwrap_or("CEF 158.0.7");
            let src_lbl = match (lang, rt.source.as_deref()) {
                (Language::ZhCn, Some("managed_cef")) => "内置独立 Chromium (CEF Chrome Runtime)",
                (Language::ZhCn, Some("override")) => "自定义 Chromium 路径",
                (Language::English, Some("managed_cef")) => "Embedded Chromium (CEF Chrome Runtime)",
                (Language::English, Some("override")) => "Custom Chromium Override",
                _ => "Ready",
            };
            format!("{src_lbl} · {ver}")
        } else {
            match lang {
                Language::ZhCn => "尚未安装内置 Chromium (CEF) 运行时（不绑定安装包，开启后按需下载）".into(),
                Language::English => "Embedded Chromium (CEF) runtime not installed (not bundled; downloaded on demand when enabled)".into(),
            }
        };

        self.settings_card(p)
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "启用内置浏览器",
                    Language::English => "Enable Built-in Browser",
                },
                match lang {
                    Language::ZhCn => "按需下载独立 Chromium (CEF Chrome Runtime)，原生支持 60 FPS 离屏渲染与完整 Chrome 扩展",
                    Language::English => "Downloads standalone Chromium (CEF Chrome Runtime) on demand with 60 FPS OSR and full Chrome extensions",
                },
                self.toggle_btn(
                    "tg-brw-runtime-enabled",
                    ws.browser_runtime_enabled,
                    p,
                    cx.listener(|t, _, _, cx| {
                        let mut next = t.state.host_workspace_settings.clone();
                        next.browser_runtime_enabled = !next.browser_runtime_enabled;
                        let _ = t.state.save_host_workspace_settings(next);
                        let _ = t.state.refresh_browser_runtime_status();
                        cx.notify();
                    }),
                ),
                p,
            ))
            .child(self.setting_divider(p))
            .child(
                self.setting_row(
                    match lang {
                        Language::ZhCn => "浏览器运行时状态",
                        Language::English => "Runtime Status",
                    },
                    &rt_status_desc,
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .when(rt.downloading, |el| {
                            el.child(self.secondary_btn(
                                "btn-brw-rt-cancel",
                                i18n::text(lang, "action.cancel"),
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this.state.remove_browser_runtime();
                                    cx.notify();
                                }),
                            ))
                        })
                        .when(!rt.downloading, |el| {
                            el.child(self.secondary_btn(
                                "btn-brw-rt-download",
                                if rt_error_text.is_some() {
                                    match lang {
                                        Language::ZhCn => "重试下载",
                                        Language::English => "Retry Download",
                                    }
                                } else if is_managed_cef {
                                    match lang {
                                        Language::ZhCn => "更新运行时",
                                        Language::English => "Update Runtime",
                                    }
                                } else {
                                    match lang {
                                        Language::ZhCn => "下载内置 Chromium (CEF)",
                                        Language::English => "Download Chromium (CEF)",
                                    }
                                },
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this.state.download_browser_runtime();
                                    cx.notify();
                                }),
                            ))
                        })
                        .when(is_managed_cef && !rt.downloading, |el| {
                            el.child(self.secondary_btn(
                                "btn-brw-rt-remove",
                                match lang {
                                    Language::ZhCn => "卸载",
                                    Language::English => "Remove",
                                },
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this.state.remove_browser_runtime();
                                    cx.notify();
                                }),
                            ))
                        }),
                    p,
                ),
            )
            .when_some(rt_error_text.filter(|_| !rt.downloading), |el, err_msg| {
                el.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.status_error))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(lucide(IconName::TriangleAlert, 14., p.status_error))
                        .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.status_error)).child(err_msg)),
                )
            })
            .when(rt.downloading, |el| {
                let pct = f32::from(rt.progress_pct.clamp(5, 100));
                el.child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(rgb(p.active_bg))
                        .overflow_hidden()
                        .child(div().h_full().w(relative(pct / 100.0)).rounded_full().bg(rgb(p.accent_bg))),
                )
            })
    }

    pub(in crate::ui) fn render_browser_advanced_card(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;
        let adv_open = self.browser_advanced_open;

        // Persistent Browser Profiles
        let mut profiles_col = div().flex().flex_col().gap_1p5();
        if self.state.browser_profiles.is_empty() {
            profiles_col = profiles_col.child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.ws.browser_profiles_empty")));
        } else {
            for prof in &self.state.browser_profiles {
                let sid = prof.scope_id.clone();
                profiles_col = profiles_col.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(p.text_primary))
                        .child(format!("{} · {}", prof.scope_id, format_disk_bytes(prof.size_bytes)))
                        .child(
                            div()
                                .id(SharedString::from(format!("ws-clear-prof-{sid}")))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(p.secondary_btn_bg))
                                .border_1()
                                .border_color(rgb(p.secondary_btn_border))
                                .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                .text_color(rgb(p.status_error))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_overlay = ActiveOverlay::ConfirmClearBrowserProfile { scope_id: sid.clone() };
                                    cx.notify();
                                }))
                                .child(i18n::text(lang, "set.ws.clear_data")),
                        ),
                );
            }
        }

        self.settings_card(p)
            .child(
                div()
                    .id("btn-brw-toggle-advanced")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.browser_advanced_open = !this.browser_advanced_open;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text_primary))
                            .child(i18n::text(lang, "set.brw.advanced_heading")),
                    )
                    .child(lucide(if adv_open { IconName::ChevronDown } else { IconName::ChevronRight }, 14., p.text_secondary)),
            )
            .when(adv_open, |card| {
                card.child(self.setting_divider(p))
                    .child(self.setting_row(
                        match lang {
                            Language::ZhCn => "开发者模式",
                            Language::English => "Developer Mode",
                        },
                        match lang {
                            Language::ZhCn => "启用未打包扩展调试与详细 CDP 控制台诊断",
                            Language::English => "Enable unpacked extension debugging and verbose CDP console diagnostics",
                        },
                        self.toggle_btn(
                            "tg-brw-dev-mode",
                            ws.browser_developer_mode,
                            p,
                            cx.listener(|t, _, _, cx| {
                                let mut next = t.state.host_workspace_settings.clone();
                                next.browser_developer_mode = !next.browser_developer_mode;
                                let _ = t.state.save_host_workspace_settings(next);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(i18n::text(lang, "set.brw.proxy_url")),
                            )
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).child(i18n::text(lang, "set.brw.proxy_desc")))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().flex_1().child(Input::new(&self.ws_browser_proxy_input)))
                                    .child(self.primary_btn(
                                        "btn-save-browser-proxy",
                                        i18n::text(lang, "action.save"),
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            let mut next = this.state.host_workspace_settings.clone();
                                            let proxy = this.ws_browser_proxy_input.read(cx).value().trim().to_owned();
                                            next.browser_proxy_url = if proxy.is_empty() { None } else { Some(proxy) };
                                            if this.state.save_host_workspace_settings(next).is_ok() {
                                                let msg = i18n::text(this.state.language, "toast.ws_saved").to_owned();
                                                this.state.push_toast(ToastLevel::Success, msg);
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(self.setting_divider(p))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(i18n::text(lang, "set.ws.chromium_path")),
                            )
                            .child(self.secondary_btn(
                                "btn-test-chromium",
                                i18n::text(lang, "set.ws.test_launch"),
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this.state.test_chromium_launch();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.ws_chromium_path_input)))
                            .child(self.primary_btn(
                                "btn-save-chromium-path",
                                i18n::text(lang, "action.save"),
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let mut next = this.state.host_workspace_settings.clone();
                                    let chrom = this.ws_chromium_path_input.read(cx).value().trim().to_owned();
                                    next.chromium_path_override = if chrom.is_empty() { None } else { Some(chrom) };
                                    if this.state.save_host_workspace_settings(next).is_ok() {
                                        let msg = i18n::text(this.state.language, "toast.ws_saved").to_owned();
                                        this.state.push_toast(ToastLevel::Success, msg);
                                    }
                                    cx.notify();
                                }),
                            )),
                    )
                    .when_some(self.state.chromium_probe.as_ref(), |el, probe| {
                        el.child(div().text_xs().text_color(if probe.found { rgb(p.status_ok) } else { rgb(p.status_error) }).child(format!(
                            "{} {}",
                            probe.path.as_deref().unwrap_or(""),
                            probe.detail
                        )))
                    })
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.ws.max_browsers"),
                        i18n::text(lang, "set.ws.max_browsers_desc"),
                        self.dropdown_trigger("dd-brw-max", "browser_max_instances", format!("{}", ws.browser_max_instances), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.ws.idle_ttl"),
                        i18n::text(lang, "set.ws.idle_ttl_desc"),
                        self.dropdown_trigger("dd-brw-ttl", "browser_idle_ttl", format!("{} min", ws.browser_idle_ttl_mins), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(i18n::text(lang, "set.ws.browser_profiles")),
                            )
                            .child(profiles_col),
                    )
            })
    }
}
