//! Settings → Browser: General & Links card and Browsing Data / Downloads card (`#7`, `#9`, `#12`).

use akmux_protocol::*;
use gpui_kit::*;

use super::url_target_label;
use crate::i18n::{self, Language};
use crate::state::HostBrowserPurpose;
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    pub(in crate::ui) fn render_browser_general_card(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;

        let engine_label = if ws.browser_search_engine.contains("google.com") {
            "Google"
        } else if ws.browser_search_engine.contains("duckduckgo.com") {
            "DuckDuckGo"
        } else if ws.browser_search_engine.contains("baidu.com") {
            "百度"
        } else {
            "Bing"
        };
        let viewport_label = match ws.browser_default_viewport {
            BrowserViewportPreset::Auto => i18n::text(lang, "browser.vp_auto"),
            BrowserViewportPreset::Desktop => "Desktop 1280×800",
            BrowserViewportPreset::Tablet => "Tablet 820×1180",
            BrowserViewportPreset::Mobile => "Mobile 390×844",
        };

        self.settings_card(p)
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "网页 URL 和链接打开位置",
                    Language::English => "Open Web URLs & Links in",
                },
                match lang {
                    Language::ZhCn => "点击外部 http(s) 链接时的默认打开位置",
                    Language::English => "Where external http(s) links open when clicked in chat",
                },
                self.dropdown_trigger(
                    "dd-brw-web-url",
                    "browser_web_url_target",
                    url_target_label(lang, ws.browser_web_url_target).to_owned(),
                    None,
                    false,
                    p,
                    cx,
                ),
                p,
            ))
            .child(self.setting_divider(p))
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "本地 URL 打开位置",
                    Language::English => "Open Localhost URLs in",
                },
                match lang {
                    Language::ZhCn => "localhost / 127.0.0.1 本地开发预览链接的打开位置",
                    Language::English => "Where localhost / 127.0.0.1 preview links open",
                },
                self.dropdown_trigger(
                    "dd-brw-local-url",
                    "browser_local_url_target",
                    url_target_label(lang, ws.browser_local_url_target).to_owned(),
                    None,
                    false,
                    p,
                    cx,
                ),
                p,
            ))
            .child(self.setting_divider(p))
            .child(self.setting_row(
                i18n::text(lang, "set.brw.search_engine"),
                i18n::text(lang, "set.brw.search_engine_desc"),
                self.dropdown_trigger("dd-brw-engine", "browser_search_engine", engine_label.to_owned(), None, false, p, cx),
                p,
            ))
            .child(self.setting_divider(p))
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "始终显示完整 URL",
                    Language::English => "Always Show Full URL",
                },
                match lang {
                    Language::ZhCn => "在内置浏览器地址栏显示包含协议与路径的完整地址",
                    Language::English => "Show scheme and full path in the built-in browser address bar",
                },
                self.toggle_btn(
                    "tg-brw-full-url",
                    ws.browser_show_full_url,
                    p,
                    cx.listener(|t, _, _, cx| {
                        let mut next = t.state.host_workspace_settings.clone();
                        next.browser_show_full_url = !next.browser_show_full_url;
                        let _ = t.state.save_host_workspace_settings(next);
                        cx.notify();
                    }),
                ),
                p,
            ))
            .child(self.setting_divider(p))
            .child(self.setting_row(
                i18n::text(lang, "set.ws.default_viewport"),
                i18n::text(lang, "set.ws.default_viewport_desc"),
                self.dropdown_trigger("dd-brw-vp", "browser_viewport", viewport_label.to_owned(), None, false, p, cx),
                p,
            ))
    }

    pub(in crate::ui) fn render_browser_data_card(&self, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        let ws = &self.state.host_workspace_settings;
        let dl_dir_display = ws
            .browser_download_dir
            .as_deref()
            .or(self.state.browser_runtime_status.default_download_dir.as_deref())
            .unwrap_or(match lang {
                Language::ZhCn => "系统 XDG 默认下载目录",
                Language::English => "System XDG default download directory",
            });

        self.settings_card(p)
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "清除浏览数据",
                    Language::English => "Clear Browsing Data",
                },
                match lang {
                    Language::ZhCn => "清空 Cookie、缓存与浏览历史记录",
                    Language::English => "Remove cookies, cached files, and browsing history",
                },
                self.secondary_btn(
                    "btn-brw-clear-all",
                    i18n::text(lang, "set.ws.clear_data"),
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.active_overlay = ActiveOverlay::ConfirmClearBrowserData;
                        cx.notify();
                    }),
                ),
                p,
            ))
            .child(self.setting_divider(p))
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "批注截图",
                    Language::English => "Annotate Screenshots",
                },
                match lang {
                    Language::ZhCn => "在截取网页元素或截图时自动附加元素边框与批注元数据",
                    Language::English => "Automatically attach visual highlight annotations to browser screenshots",
                },
                self.toggle_btn(
                    "tg-brw-annotate",
                    ws.browser_annotate_screenshots,
                    p,
                    cx.listener(|t, _, _, cx| {
                        let mut next = t.state.host_workspace_settings.clone();
                        next.browser_annotate_screenshots = !next.browser_annotate_screenshots;
                        let _ = t.state.save_host_workspace_settings(next);
                        cx.notify();
                    }),
                ),
                p,
            ))
            .child(self.setting_divider(p))
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "下载位置",
                    Language::English => "Download Location",
                },
                dl_dir_display,
                self.secondary_btn(
                    "btn-brw-dl-dir",
                    match lang {
                        Language::ZhCn => "更改位置",
                        Language::English => "Change",
                    },
                    p,
                    cx.listener(|this, _, window, cx| {
                        this.open_host_browser(HostBrowserPurpose::BrowserDownloadDir, Vec::new(), window, cx);
                    }),
                ),
                p,
            ))
            .child(self.setting_divider(p))
            .child(self.setting_row(
                match lang {
                    Language::ZhCn => "下载前询问每个文件的保存位置",
                    Language::English => "Ask where to save each file before downloading",
                },
                match lang {
                    Language::ZhCn => "启用后将在保存 PDF / 截图或下载前提示确认",
                    Language::English => "Prompt for confirmation before saving browser downloads",
                },
                self.toggle_btn(
                    "tg-brw-ask-dl",
                    ws.browser_ask_download_location,
                    p,
                    cx.listener(|t, _, _, cx| {
                        let mut next = t.state.host_workspace_settings.clone();
                        next.browser_ask_download_location = !next.browser_ask_download_location;
                        let _ = t.state.save_host_workspace_settings(next);
                        cx.notify();
                    }),
                ),
                p,
            ))
    }
}
