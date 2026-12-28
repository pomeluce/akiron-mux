//! Settings → Browser → Extensions Manager (`#2`, `#3`, `#7`).
//!
//! - Clean in-app extension manager (no native Chromium manager redirect buttons)
//! - Developer Mode toggle in header; ONLY when enabled reveals the 3 developer actions:
//!   `Load unpacked`, `Pack extension` (.zip), and `Update`
//! - Uniform `h_8()` height alignment across inputs & action buttons.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::state::HostBrowserPurpose;
use crate::theme::NeutralPalette;
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(super) fn render_browser_extensions_page(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let dev_mode = self.state.host_workspace_settings.browser_developer_mode;
        let query = self.browser_ui.ext_search_input.read(cx).value().trim().to_ascii_lowercase();

        let filtered: Vec<_> = self
            .state
            .browser_extensions
            .iter()
            .filter(|ext| {
                query.is_empty()
                    || ext.name.to_ascii_lowercase().contains(&query)
                    || ext.id.to_ascii_lowercase().contains(&query)
                    || ext.description.as_deref().unwrap_or("").to_ascii_lowercase().contains(&query)
            })
            .cloned()
            .collect();

        let mut list_col = div().flex().flex_col().gap_2();
        if filtered.is_empty() {
            list_col = list_col.child(
                div()
                    .p_5()
                    .rounded_xl()
                    .bg(rgb(p.sidebar_bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(lucide(IconName::Puzzle, 20., p.text_secondary))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(p.text_secondary))
                            .text_center()
                            .child(if self.state.browser_extensions.is_empty() {
                                i18n::pick(
                                    lang,
                                    "尚未安装任何扩展程序。可粘贴应用商店链接/ID 安装，或开启开发者模式加载本地未打包扩展。",
                                    "No extensions installed. Paste a Web Store URL/ID to install, or enable Developer Mode to load unpacked extensions.",
                                )
                            } else {
                                i18n::pick(lang, "未找到匹配的扩展程序", "No matching extensions found")
                            }),
                    ),
            );
        } else {
            for (idx, ext) in filtered.iter().enumerate() {
                let eid_tg = ext.id.clone();
                let eid_rm = ext.id.clone();
                let next_en = !ext.enabled;

                list_col = list_col.child(
                    div()
                        .p_3()
                        .rounded_xl()
                        .bg(rgb(p.sidebar_bg))
                        .border_1()
                        .border_color(rgb(p.border))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_start()
                                        .gap_2p5()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .w(px(32.))
                                                .h(px(32.))
                                                .rounded_lg()
                                                .bg(rgb(p.canvas_bg))
                                                .border_1()
                                                .border_color(rgb(p.border))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .child(lucide(IconName::Puzzle, 15., if ext.enabled { p.accent_bg } else { p.text_secondary })),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_0p5()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(rgb(p.text_primary))
                                                                .truncate()
                                                                .child(ext.name.clone()),
                                                        )
                                                        .when(!ext.version.is_empty(), |el| {
                                                            el.child(div().text_size(px(11.)).text_color(rgb(p.text_secondary)).child(format!("v{}", ext.version)))
                                                        }),
                                                )
                                                .when_some(ext.description.clone(), |el, desc| el.child(div().text_xs().text_color(rgb(p.text_secondary)).child(desc)))
                                                .when(dev_mode, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(rgb(p.text_secondary))
                                                            .truncate()
                                                            .child(format!("ID: {} · {}", ext.id, ext.path)),
                                                    )
                                                }),
                                        ),
                                )
                                .child(self.toggle_btn(
                                    SharedString::from(format!("brw-ext-tg-{idx}")),
                                    ext.enabled,
                                    p,
                                    cx.listener(move |this, _, _, cx| {
                                        let _ = this.state.toggle_browser_extension(&eid_tg, next_en);
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div().pt_1p5().border_t_1().border_color(rgb(p.border)).flex().items_center().justify_end().gap_2().child(
                                div()
                                    .id(SharedString::from(format!("brw-ext-rm-{idx}")))
                                    .h(px(28.))
                                    .px_2p5()
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .bg(rgb(p.secondary_btn_bg))
                                    .border_1()
                                    .border_color(rgb(p.secondary_btn_border))
                                    .hover(|s| s.bg(rgb(p.secondary_btn_hover)))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(rgb(p.status_error))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let _ = this.state.remove_browser_extension(&eid_rm);
                                        cx.notify();
                                    }))
                                    .child(lucide(IconName::Trash, 12., p.status_error))
                                    .child(i18n::pick(lang, "移除", "Remove")),
                            ),
                        ),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            // Top bar with Back header on left and Chromium-style Developer Mode toggle on right (`#3`)
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap_4()
                    .child(self.browser_subpage_header(
                        i18n::pick(lang, "扩展程序管理", "Extensions Manager"),
                        i18n::pick(
                            lang,
                            "管理内置 Chromium (CEF) 扩展程序的启停、安装来源与开发者工具",
                            "Manage Embedded Chromium (CEF) extensions, sources, and developer tools",
                        ),
                        p,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pb_0p5()
                            .flex_shrink_0()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_primary))
                                    .child(i18n::pick(lang, "开发者模式", "Developer mode")),
                            )
                            .child(self.toggle_btn(
                                "tg-brw-ext-dev-mode",
                                dev_mode,
                                p,
                                cx.listener(|t, _, _, cx| {
                                    let mut next = t.state.host_workspace_settings.clone();
                                    next.browser_developer_mode = !next.browser_developer_mode;
                                    let _ = t.state.save_host_workspace_settings(next);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            // Developer Mode Action Bar — visible ONLY when Developer Mode is ON (`#3`)
            .when(dev_mode, |el| {
                el.child(
                    self.settings_card(p).child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(self.secondary_btn(
                                "btn-brw-ext-load-unpacked",
                                i18n::pick(lang, "加载已解压的扩展程序", "Load unpacked"),
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.open_host_browser(HostBrowserPurpose::BrowserExtensionUnpacked, Vec::new(), window, cx);
                                }),
                            ))
                            .child(self.secondary_btn(
                                "btn-brw-ext-pack",
                                i18n::pick(lang, "打包扩展程序", "Pack extension"),
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.open_host_browser(HostBrowserPurpose::BrowserExtensionPackDir, Vec::new(), window, cx);
                                }),
                            ))
                            .child(self.secondary_btn(
                                "btn-brw-ext-update",
                                i18n::pick(lang, "更新", "Update"),
                                p,
                                cx.listener(|this, _, _, cx| {
                                    let _ = this.state.update_browser_extensions();
                                    cx.notify();
                                }),
                            )),
                    ),
                )
            })
            // Install from Web Store / Package Card (aligned `h_8()` inputs & buttons, `#2`)
            .child(
                self.settings_card(p).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(Input::new(&self.browser_ui.ext_install_input)))
                        .child(self.primary_btn(
                            "btn-brw-ext-install-go",
                            i18n::pick(lang, "安装扩展", "Install"),
                            p,
                            cx.listener(|this, _, window, cx| {
                                let src = this.browser_ui.ext_install_input.read(cx).value().trim().to_owned();
                                if !src.is_empty() && this.state.install_browser_extension(src).is_ok() {
                                    this.browser_ui.ext_install_input.update(cx, |i, cx| i.set_value("", window, cx));
                                }
                                cx.notify();
                            }),
                        ))
                        .child(self.secondary_btn(
                            "btn-brw-ext-browse-pkg",
                            i18n::pick(lang, "选择包", "Browse"),
                            p,
                            cx.listener(|this, _, window, cx| {
                                this.open_host_browser(HostBrowserPurpose::BrowserExtensionPackage, vec!["crx".into(), "zip".into()], window, cx);
                            }),
                        ))
                        .child(self.secondary_btn(
                            "btn-brw-ext-store-set",
                            i18n::pick(lang, "网上应用商店", "Web Store"),
                            p,
                            cx.listener(|this, _, window, cx| {
                                this.state.exit_settings();
                                let _ = this.state.open_browser_in_new_tab("https://chromewebstore.google.com/".into());
                                this.sync_browser_url_input_from_state(window, cx);
                                cx.notify();
                            }),
                        )),
                ),
            )
            // Search & Installed List
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.text_secondary)).child(match lang {
                        Language::ZhCn => format!("已安装扩展 ({})", self.state.browser_extensions.len()),
                        Language::English => format!("Installed Extensions ({})", self.state.browser_extensions.len()),
                    }))
                    .child(div().w(px(260.)).child(Input::new(&self.browser_ui.ext_search_input))),
            )
            .child(list_col)
    }
}
