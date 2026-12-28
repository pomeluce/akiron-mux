//! Built-in Browser Extensions & More (`⋮`) toolbar popover menus (`#12`, `2b`).

use gpui_kit::assets::IconName;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::{BrowserSettingsSubpage, SettingsSection};
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// ChatGPT Built-in Browser Extensions Popover (`#12`):
    /// Lists installed extensions + "管理扩展程序" (jumps to Settings → Browser) + "访问网上应用商店"
    /// (opens Chrome Web Store in a new Right Sidebar Browser tab, NEVER external OS browser).
    pub(in crate::ui) fn overlay_browser_extensions_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let installed = &self.state.browser_extensions;
        let mut card = self.popover_card(284., p).child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.text_secondary))
                .child(i18n::text(lang, "browser.extensions")),
        );

        if installed.is_empty() {
            card = card.child(div().px_2p5().py_2().text_xs().text_color(rgb(p.text_secondary)).child(match lang {
                Language::ZhCn => "尚未安装扩展程序。可访问 Chrome 网上应用商店或在管理页面导入本地扩展。",
                Language::English => "No extensions installed yet. Visit the Chrome Web Store or add a local extension in settings.",
            }));
        } else {
            for (idx, ext) in installed.iter().enumerate() {
                let eid = ext.id.clone();
                let next_en = !ext.enabled;
                card = card.child(
                    div()
                        .id(SharedString::from(format!("brw-ext-inst-{idx}")))
                        .px_2p5()
                        .py_1p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.hover_bg)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.state.toggle_browser_extension(&eid, next_en);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(icons::lucide(IconName::Puzzle, 13., if ext.enabled { p.text_primary } else { p.text_secondary }))
                                .child(div().flex_1().min_w_0().text_xs().text_color(rgb(p.text_primary)).truncate().child(ext.name.clone())),
                        )
                        .child(
                            div()
                                .w(px(7.))
                                .h(px(7.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(if ext.enabled { p.status_ok } else { p.border_strong })),
                        ),
                );
            }
        }

        card.child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                "brw-ext-manage",
                IconName::SlidersHorizontal,
                i18n::text(lang, "browser.manage_extensions"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    this.state.open_browser_settings_subpage(BrowserSettingsSubpage::Extensions);
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "brw-ext-store",
                IconName::Globe,
                match lang {
                    Language::ZhCn => "访问网上应用商店",
                    Language::English => "Visit Chrome Web Store",
                },
                p,
                cx.listener(|this, _, window, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    let _ = this.state.open_browser_in_new_tab("https://chromewebstore.google.com/".into());
                    this.sync_browser_url_input_from_state(window, cx);
                    cx.notify();
                }),
            ))
    }

    /// ChatGPT Built-in Browser More (`⋮`) Menu with all 11 requested items (`2b`):
    /// 在页面中查找 / 打印 / 缩放 / 设备工具栏 / 截取屏幕截图 / 导入 Cookie 和密码 /
    /// 密码和自动填充 / 下载 / 历史记录 / 清除浏览器数据 / 浏览器设置
    pub(in crate::ui) fn overlay_browser_more_menu(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let zoom_pct = self.state.browser_zoom_pct;
        let dev_open = self.state.browser_device_toolbar_open;

        self.popover_card(268., p)
            // 1. 在页面中查找
            .child(self.menu_item_icon(
                "bm-find",
                IconName::Search,
                i18n::text(lang, "browser.find_in_page"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.state.browser_find_open = true;
                    this.active_overlay = ActiveOverlay::None;
                    this.browser_find_input.update(cx, |i, cx| i.focus(window, cx));
                    cx.notify();
                }),
            ))
            // 2. 打印
            .child(self.menu_item_icon(
                "bm-print",
                IconName::Printer,
                i18n::text(lang, "browser.print"),
                p,
                cx.listener(|this, _, _, cx| {
                    let _ = this.state.browser_print_to_pdf();
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            // 3. 缩放 (`-` / `100%` / `+` inline row)
            .child(
                div()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .text_color(rgb(p.text_primary))
                            .child(icons::lucide(IconName::ZoomIn, 14., p.text_secondary))
                            .child(i18n::text(lang, "browser.zoom")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("bm-zoom-out")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let _ = this.state.browser_adjust_zoom(-10);
                                        cx.notify();
                                    }))
                                    .child(icons::lucide(IconName::ZoomOut, 12., p.text_primary)),
                            )
                            .child(
                                div()
                                    .id("bm-zoom-reset")
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .text_xs()
                                    .text_color(rgb(p.text_primary))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let delta = 100 - (this.state.browser_zoom_pct as i32);
                                        let _ = this.state.browser_adjust_zoom(delta);
                                        cx.notify();
                                    }))
                                    .child(format!("{zoom_pct}%")),
                            )
                            .child(
                                div()
                                    .id("bm-zoom-in")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .border_1()
                                    .border_color(rgb(p.border))
                                    .hover(|s| s.bg(rgb(p.hover_bg)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let _ = this.state.browser_adjust_zoom(10);
                                        cx.notify();
                                    }))
                                    .child(icons::lucide(IconName::ZoomIn, 12., p.text_primary)),
                            ),
                    ),
            )
            // 4. 设备工具栏
            .child(self.menu_item_icon(
                "bm-device-bar",
                IconName::Smartphone,
                if dev_open {
                    match lang {
                        Language::ZhCn => "设备工具栏  ✓",
                        Language::English => "Device toolbar  ✓",
                    }
                } else {
                    i18n::text(lang, "browser.device_toolbar")
                },
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.browser_device_toolbar_open = !this.state.browser_device_toolbar_open;
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            // 5. 截取屏幕截图
            .child(self.menu_item_icon(
                "bm-screenshot",
                IconName::Camera,
                i18n::text(lang, "browser.screenshot"),
                p,
                cx.listener(|this, _, _, cx| {
                    let _ = this.state.browser_capture_screenshot(false);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            // Direct Console & Take Control toggles (`P1-7`)
            .child(self.menu_item_icon(
                "bm-console",
                IconName::Terminal,
                i18n::text(lang, "browser.console"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.toggle_browser_drawer(crate::state::BrowserDrawerKind::Console);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "bm-takeover",
                IconName::MousePointerClick,
                if self.state.browser_session.as_ref().is_some_and(|s| s.human_takeover) {
                    i18n::text(lang, "browser.release")
                } else {
                    i18n::text(lang, "browser.take_control")
                },
                p,
                cx.listener(|this, _, _, cx| {
                    let _ = this.state.toggle_browser_takeover();
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            // 6. 导入 Cookie 和密码
            .child(self.menu_item_icon(
                "bm-import-cookies",
                IconName::Download,
                i18n::text(lang, "browser.import_cookies"),
                p,
                cx.listener(|this, _, _, cx| {
                    let _ = this.state.browser_open_headed_profile(None, Some("chrome://settings/importData".into()));
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            // 7. 密码和自动填充 (opens Chromium-style Password Manager secondary sub-page)
            .child(self.menu_item_icon(
                "bm-passwords",
                IconName::SlidersHorizontal,
                i18n::text(lang, "browser.passwords"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    this.state.open_browser_settings_subpage(BrowserSettingsSubpage::Passwords);
                    cx.notify();
                }),
            ))
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            // 8. 下载
            .child(self.menu_item_icon(
                "bm-downloads",
                IconName::Download,
                i18n::text(lang, "browser.downloads"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.toggle_browser_drawer(crate::state::BrowserDrawerKind::Downloads);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            // 9. 历史记录
            .child(self.menu_item_icon(
                "bm-history",
                IconName::Clock,
                i18n::text(lang, "browser.history"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.state.toggle_browser_drawer(crate::state::BrowserDrawerKind::History);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            // 10. 清除浏览器数据
            .child(self.menu_item_danger_icon(
                "bm-clear-data",
                IconName::Trash,
                i18n::text(lang, "browser.clear_data"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::ConfirmClearBrowserData;
                    cx.notify();
                }),
            ))
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            // 11. 浏览器设置 (direct jump to Settings → Browser!)
            .child(self.menu_item_icon(
                "bm-settings",
                IconName::Settings,
                i18n::text(lang, "browser.settings"),
                p,
                cx.listener(|this, _, _, cx| {
                    this.active_overlay = ActiveOverlay::None;
                    this.state.open_settings(Some(SettingsSection::Browser));
                    cx.notify();
                }),
            ))
    }
}
