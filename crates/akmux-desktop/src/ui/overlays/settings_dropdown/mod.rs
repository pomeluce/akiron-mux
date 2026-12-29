//! Anchored popovers for Sidebar section menus (`workspace_menus.rs`), Changes Scope menu (`diff_scope.rs`),
//! and ChatGPT-style Settings dropdowns (`options.rs`, `apply.rs`, `#21`, `#24`).

mod apply;
mod diff_scope;
mod options;
mod right_menus;
mod workspace_menus;

use akmux_protocol::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{icons, ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Unified ChatGPT-style Settings Dropdown popover (supports searchable system fonts & standard options, `#21`, `#24`).
    pub(in crate::ui) fn overlay_settings_dropdown(&self, key: String, searchable: bool, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let filter_q = if searchable {
            self.dropdown_filter_input.read(cx).value().trim().to_ascii_lowercase()
        } else {
            String::new()
        };
        let options = self.settings_dropdown_options(&key, &filter_q, p);

        let mut list = div().id("settings-dd-scroll").max_h(px(280.)).overflow_y_scroll().flex().flex_col().gap_0p5();
        for (idx, (val, lbl, dot_opt, active)) in options.into_iter().take(120).enumerate() {
            let key_c = key.clone();
            let val_c = val.clone();
            let is_font = matches!(key.as_str(), "ui_font" | "content_font" | "code_font" | "terminal_font");
            list = list.child(
                div()
                    .id(SharedString::from(format!("sdd-opt-{idx}")))
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if active { rgb(p.active_bg) } else { rgb(p.popover_bg) })
                    .hover(|s| s.bg(rgb(p.hover_bg)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_sm()
                    .text_color(rgb(p.text_primary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_settings_dropdown_value(&key_c, &val_c);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .when_some(dot_opt, |el, hex| el.child(div().w(px(10.)).h(px(10.)).rounded_full().flex_shrink_0().bg(rgb(hex))))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .when(is_font && !val.is_empty(), |el| el.font_family(SharedString::from(val.clone())))
                                    .child(lbl),
                            ),
                    )
                    .when(active, |el| el.child(icons::lucide(IconName::Check, 13., p.accent_bg))),
            );
        }

        let width = if searchable { 280. } else { 236. };
        self.popover_card(width, p)
            .when(searchable, |el| el.child(div().pb_1().child(Input::new(&self.dropdown_filter_input))))
            .child(list)
    }

    pub(in crate::ui) fn settings_dropdown_browser_options(&self, key: &str) -> Vec<(String, String, Option<u32>, bool)>
    {
        let lang = self.state.language;
        match key {
            "browser_search_engine" => {
                let cur = self.state.host_workspace_settings.browser_search_engine.as_str();
                vec![
                    ("bing".into(), "Bing".into(), None, cur.contains("bing.com")),
                    ("google".into(), "Google".into(), None, cur.contains("google.com")),
                    ("duckduckgo".into(), "DuckDuckGo".into(), None, cur.contains("duckduckgo.com")),
                    ("baidu".into(), "百度".into(), None, cur.contains("baidu.com")),
                ]
            }
            "browser_viewport" => {
                let cur = self.state.host_workspace_settings.browser_default_viewport;
                vec![
                    ("auto".into(), i18n::text(lang, "browser.vp_auto").into(), None, cur == BrowserViewportPreset::Auto),
                    ("desktop".into(), "Desktop 1280×800".into(), None, cur == BrowserViewportPreset::Desktop),
                    ("tablet".into(), "Tablet 768×1024".into(), None, cur == BrowserViewportPreset::Tablet),
                    ("mobile".into(), "Mobile 390×844".into(), None, cur == BrowserViewportPreset::Mobile),
                ]
            }
            "browser_permission" => {
                let cur = self.state.host_workspace_settings.browser_permission_mode;
                vec![
                    (
                        "localhost".into(),
                        i18n::text(lang, "set.brw.perm_localhost").into(),
                        None,
                        cur == BrowserAgentPermissionMode::LocalhostOnly,
                    ),
                    (
                        "ask".into(),
                        i18n::text(lang, "set.brw.perm_ask").into(),
                        None,
                        cur == BrowserAgentPermissionMode::AskEveryTime,
                    ),
                    (
                        "allowlist".into(),
                        i18n::text(lang, "set.brw.perm_allowlist").into(),
                        None,
                        cur == BrowserAgentPermissionMode::Allowlist,
                    ),
                ]
            }
            "browser_web_url_target" => {
                let cur = self.state.host_workspace_settings.browser_web_url_target;
                vec![
                    (
                        "built_in".into(),
                        match lang {
                            Language::ZhCn => "内置浏览器".into(),
                            Language::English => "Built-in Browser".into(),
                        },
                        None,
                        cur == UrlOpenTarget::BuiltIn,
                    ),
                    (
                        "system".into(),
                        match lang {
                            Language::ZhCn => "系统默认浏览器".into(),
                            Language::English => "System Default Browser".into(),
                        },
                        None,
                        cur == UrlOpenTarget::System,
                    ),
                ]
            }
            "browser_local_url_target" => {
                let cur = self.state.host_workspace_settings.browser_local_url_target;
                vec![
                    (
                        "built_in".into(),
                        match lang {
                            Language::ZhCn => "内置浏览器".into(),
                            Language::English => "Built-in Browser".into(),
                        },
                        None,
                        cur == UrlOpenTarget::BuiltIn,
                    ),
                    (
                        "system".into(),
                        match lang {
                            Language::ZhCn => "系统默认浏览器".into(),
                            Language::English => "System Default Browser".into(),
                        },
                        None,
                        cur == UrlOpenTarget::System,
                    ),
                ]
            }
            "browser_site_camera" | "browser_site_mic" | "browser_site_location" | "browser_site_notifications" | "browser_site_clipboard" => {
                let perms = &self.state.host_workspace_settings.browser_site_permissions;
                let cur = match key {
                    "browser_site_camera" => perms.camera,
                    "browser_site_mic" => perms.microphone,
                    "browser_site_location" => perms.location,
                    "browser_site_notifications" => perms.notifications,
                    _ => perms.clipboard,
                };
                vec![
                    (
                        "ask".into(),
                        match lang {
                            Language::ZhCn => "每次询问".into(),
                            Language::English => "Ask".into(),
                        },
                        None,
                        cur == BrowserSitePermission::Ask,
                    ),
                    (
                        "allow".into(),
                        match lang {
                            Language::ZhCn => "允许".into(),
                            Language::English => "Allow".into(),
                        },
                        None,
                        cur == BrowserSitePermission::Allow,
                    ),
                    (
                        "block".into(),
                        match lang {
                            Language::ZhCn => "阻止".into(),
                            Language::English => "Block".into(),
                        },
                        None,
                        cur == BrowserSitePermission::Block,
                    ),
                ]
            }
            "browser_max_instances" => {
                let cur = self.state.host_workspace_settings.browser_max_instances;
                [1u32, 2, 3, 4, 6].into_iter().map(|n| (n.to_string(), format!("{n}"), None, cur == n)).collect()
            }
            "browser_idle_ttl" => {
                let cur = self.state.host_workspace_settings.browser_idle_ttl_mins;
                [5u32, 15, 30, 60, 120].into_iter().map(|m| (m.to_string(), format!("{m} min"), None, cur == m)).collect()
            }
            "code_review_lang" => {
                let cur = self.state.host_workspace_settings.code_review_language.as_str();
                vec![
                    ("auto".into(), i18n::text(lang, "set.cr.lang_auto").into(), None, cur == "auto" || cur.is_empty()),
                    ("zh-CN".into(), "简体中文".into(), None, cur == "zh-CN"),
                    ("en".into(), "English".into(), None, cur == "en"),
                ]
            }
            _ => Vec::new(),
        }
    }
}
