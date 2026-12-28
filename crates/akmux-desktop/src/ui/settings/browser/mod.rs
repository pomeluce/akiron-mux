//! Settings → Browser (`#7`, `#9`, `#12`): Chromium-style Browser Settings Center with
//! Embedded Chromium (CEF 158) on-demand runtime management and clean secondary drill-down pages:
//! - `Main`: CEF Engine & Advanced (`runtime_card.rs`), General & Data (`general_card.rs`), Secondary Navigation Rows (`>`)
//! - `Extensions`: dedicated sub-page (`extensions.rs`)
//! - `Passwords`: dedicated sub-page (`passwords.rs`)
//! - `SitePermissions`: dedicated sub-page (`permissions.rs`)

mod extensions;
mod general_card;
mod passwords;
mod permissions;
mod runtime_card;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::BrowserSettingsSubpage;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

pub(in crate::ui) fn format_disk_bytes(bytes: u64) -> String
{
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(in crate::ui) fn url_target_label(lang: Language, t: UrlOpenTarget) -> &'static str
{
    match (lang, t) {
        (Language::ZhCn, UrlOpenTarget::BuiltIn) => "内置浏览器",
        (Language::ZhCn, UrlOpenTarget::System) => "系统默认浏览器",
        (Language::English, UrlOpenTarget::BuiltIn) => "Built-in Browser",
        (Language::English, UrlOpenTarget::System) => "System Default Browser",
    }
}

impl AkironMuxApp
{
    pub(in crate::ui) fn render_settings_browser(&self, p: NeutralPalette, cx: &mut Context<Self>) -> AnyElement
    {
        match self.state.browser_settings_subpage {
            BrowserSettingsSubpage::Main => self.render_browser_main_page(p, cx).into_any_element(),
            BrowserSettingsSubpage::Extensions => self.render_browser_extensions_page(p, cx).into_any_element(),
            BrowserSettingsSubpage::Passwords => self.render_browser_passwords_page(p, cx).into_any_element(),
            BrowserSettingsSubpage::SitePermissions => self.render_browser_permissions_page(p, cx).into_any_element(),
        }
    }

    /// Shared Chromium-style back header for Settings → Browser secondary sub-pages (`#7`).
    pub(in crate::ui) fn browser_subpage_header(&self, title: &str, subtitle: &str, p: NeutralPalette, cx: &mut Context<Self>) -> Div
    {
        let lang = self.state.language;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("btn-brw-subpage-back")
                    .cursor_pointer()
                    .self_start()
                    .h(px(28.))
                    .px_2()
                    .rounded_lg()
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(rgb(p.text_secondary))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.set_browser_settings_subpage(BrowserSettingsSubpage::Main);
                        cx.notify();
                    }))
                    .child(lucide(IconName::ArrowLeft, 13., p.text_secondary))
                    .child(match lang {
                        Language::ZhCn => "返回浏览器设置",
                        Language::English => "Back to Browser Settings",
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_primary)).child(title.to_owned()))
                    .when(!subtitle.is_empty(), |el| {
                        el.child(div().text_xs().text_color(rgb(p.text_secondary)).child(subtitle.to_owned()))
                    }),
            )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn browser_nav_row(
        &self,
        id: &'static str,
        icon: IconName,
        title: &str,
        subtitle: &str,
        badge: Option<String>,
        target: BrowserSettingsSubpage,
        p: NeutralPalette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div>
    {
        div()
            .id(id)
            .px_2p5()
            .py_2()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.hover_bg)))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.set_browser_settings_subpage(target);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .w(px(30.))
                            .h(px(30.))
                            .rounded_lg()
                            .bg(rgb(p.sidebar_bg))
                            .border_1()
                            .border_color(rgb(p.border))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(lucide(icon, 14., p.text_primary)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .min_w_0()
                            .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(rgb(p.text_primary)).child(title.to_owned()))
                            .child(div().text_xs().text_color(rgb(p.text_secondary)).truncate().child(subtitle.to_owned())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .when_some(badge, |el, b| {
                        el.child(
                            div()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(rgb(p.sidebar_bg))
                                .border_1()
                                .border_color(rgb(p.border))
                                .text_size(px(11.))
                                .text_color(rgb(p.text_secondary))
                                .child(b),
                        )
                    })
                    .child(lucide(IconName::ChevronRight, 14., p.text_secondary)),
            )
    }

    fn render_browser_main_page(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let ext_badge = match lang {
            Language::ZhCn => format!("{} 个扩展", self.state.browser_extensions.len()),
            Language::English => format!("{} installed", self.state.browser_extensions.len()),
        };
        let pwd_badge = match lang {
            Language::ZhCn => format!("{} 条凭据", self.state.browser_passwords.len()),
            Language::English => format!("{} saved", self.state.browser_passwords.len()),
        };

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.browser")),
            )
            // 0. Embedded Chromium (CEF 158) Engine
            .child(self.settings_section_heading(
                match lang {
                    Language::ZhCn => "内置浏览器引擎（Chromium · CEF 158）",
                    Language::English => "Built-in Browser Engine (Embedded Chromium · CEF 158)",
                },
                p,
            ))
            .child(self.render_browser_runtime_card(p, cx))
            // 1. Secondary Sub-Pages: Extensions, Password Manager, Site Permissions (`#7`)
            .child(self.settings_section_heading(
                match lang {
                    Language::ZhCn => "扩展程序、密码与权限管理",
                    Language::English => "Extensions, Passwords & Site Permissions",
                },
                p,
            ))
            .child(
                self.settings_card(p)
                    .child(self.browser_nav_row(
                        "nav-brw-extensions",
                        IconName::Puzzle,
                        i18n::pick(lang, "扩展程序管理", "Extensions Manager"),
                        i18n::pick(
                            lang,
                            "管理已安装扩展的启停、安装本地或商店扩展，以及开发者模式工具",
                            "Enable/disable extensions, install packages, and use Developer Mode tools",
                        ),
                        Some(ext_badge),
                        BrowserSettingsSubpage::Extensions,
                        p,
                        cx,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.browser_nav_row(
                        "nav-brw-passwords",
                        IconName::Lock,
                        i18n::pick(lang, "密码管理器与自动填充", "Password Manager & Autofill"),
                        i18n::pick(
                            lang,
                            "搜索、查看/复制与管理加密保存的网站密码和自动填充联系信息",
                            "Search, reveal/copy, and manage encrypted website passwords and autofill contacts",
                        ),
                        Some(pwd_badge),
                        BrowserSettingsSubpage::Passwords,
                        p,
                        cx,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.browser_nav_row(
                        "nav-brw-permissions",
                        IconName::Shield,
                        match lang {
                            Language::ZhCn => "网站设置与 Agent 权限",
                            Language::English => "Site Settings & Agent Permissions",
                        },
                        match lang {
                            Language::ZhCn => "配置 Agent 导航白名单、JavaScript 执行权限以及摄像头/麦克风/位置/通知/剪贴板策略",
                            Language::English => "Configure Agent navigation allowlist, JS evaluation gate, and site capability permissions",
                        },
                        None,
                        BrowserSettingsSubpage::SitePermissions,
                        p,
                        cx,
                    )),
            )
            // 2. General & Links
            .child(self.settings_section_heading(
                match lang {
                    Language::ZhCn => "常规与链接打开方式",
                    Language::English => "General & Links",
                },
                p,
            ))
            .child(self.render_browser_general_card(p, cx))
            // 3. Browsing Data, History & Downloads
            .child(self.settings_section_heading(
                match lang {
                    Language::ZhCn => "浏览数据、历史与下载",
                    Language::English => "Browsing Data, History & Downloads",
                },
                p,
            ))
            .child(self.render_browser_data_card(p, cx))
            // 4. Advanced & Developer Mode
            .child(self.render_browser_advanced_card(p, cx))
    }
}
