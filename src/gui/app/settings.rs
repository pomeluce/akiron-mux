#[cfg(target_os = "linux")]
use akmux_core::core::model::LinuxTitlebarStyle;
use akmux_core::core::model::{Language, ThemeModePreference};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::IconName;
use gpui_kit::prelude::*;
use gpui_kit::{div, hsla, px, AnyElement, Context, FontWeight};

use super::{AkmuxApp, PendingNavigation};
use crate::gui::i18n;
use crate::gui::icons;
use crate::gui::theme::{glass_card, glass_inset_panel, glass_pill_button, PillVariant};

impl AkmuxApp
{
    pub(super) fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement
    {
        let p = self.palette();
        let language = self.language();
        let theme_pref = self.config.ui.theme;
        #[cfg(target_os = "linux")]
        let linux_titlebar = self.config.ui.linux_titlebar;
        let reduce_transparency = self.config.ui.reduce_transparency;
        let reduce_motion = self.config.ui.reduce_motion;
        let config_path = self.service.as_ref().map(|s| s.config_path().display().to_string()).unwrap_or_default();

        let mut appearance_card = glass_card(div().flex().flex_col().gap_4().flex_1().min_w(px(0.)).p_5(), p)
            .child(div().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(self.tr("settings.appearance")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child(self.tr("settings.theme")))
                    .child(
                        glass_inset_panel(div().flex().gap_1().p_1(), p)
                            .child(
                                glass_pill_button("theme-system", p, PillVariant::Ghost, theme_pref == ThemeModePreference::System)
                                    .child(self.tr("theme.system"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update_ui(|ui| ui.theme = ThemeModePreference::System, window, cx);
                                    })),
                            )
                            .child(
                                glass_pill_button("theme-light", p, PillVariant::Ghost, theme_pref == ThemeModePreference::Light)
                                    .child(self.tr("theme.light"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update_ui(|ui| ui.theme = ThemeModePreference::Light, window, cx);
                                    })),
                            )
                            .child(
                                glass_pill_button("theme-dark", p, PillVariant::Ghost, theme_pref == ThemeModePreference::Dark)
                                    .child(self.tr("theme.dark"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update_ui(|ui| ui.theme = ThemeModePreference::Dark, window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child(self.tr("settings.language")))
                    .child(
                        glass_inset_panel(div().flex().gap_1().p_1(), p)
                            .child(
                                glass_pill_button("lang-zh", p, PillVariant::Ghost, language == Language::ZhCn)
                                    .child(i18n::language_name(Language::ZhCn))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update_ui(|ui| ui.language = Language::ZhCn, window, cx);
                                    })),
                            )
                            .child(
                                glass_pill_button("lang-en", p, PillVariant::Ghost, language == Language::English)
                                    .child(i18n::language_name(Language::English))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update_ui(|ui| ui.language = Language::English, window, cx);
                                    })),
                            ),
                    ),
            );

        #[cfg(target_os = "linux")]
        {
            appearance_card = appearance_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child(self.tr("settings.linux_titlebar")))
                    .child(
                        glass_inset_panel(div().flex().gap_1().p_1(), p)
                            .child(
                                glass_pill_button("linux-tb-embedded", p, PillVariant::Ghost, linux_titlebar == LinuxTitlebarStyle::Embedded)
                                    .child(self.tr("linux_titlebar.embedded"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update_ui(|ui| ui.linux_titlebar = LinuxTitlebarStyle::Embedded, window, cx);
                                    })),
                            )
                            .child(
                                glass_pill_button("linux-tb-system", p, PillVariant::Ghost, linux_titlebar == LinuxTitlebarStyle::System)
                                    .child(self.tr("linux_titlebar.system"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.update_ui(|ui| ui.linux_titlebar = LinuxTitlebarStyle::System, window, cx);
                                    })),
                            ),
                    ),
            );
        }

        let appearance_card = appearance_card
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child(self.tr("settings.reduce_transparency")))
                    .child(
                        Switch::new("toggle-transparency")
                            .checked(reduce_transparency)
                            .on_change(cx.listener(|this, next, window, cx| {
                                this.update_ui(|ui| ui.reduce_transparency = *next, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child(self.tr("settings.reduce_motion")))
                    .child(Switch::new("toggle-motion").checked(reduce_motion).on_change(cx.listener(|this, next, window, cx| {
                        this.update_ui(|ui| ui.reduce_motion = *next, window, cx);
                    }))),
            );

        let security_card = glass_card(div().flex().flex_col().gap_4().flex_1().min_w(px(0.)).p_5(), p)
            .child(div().text_xs().text_color(p.muted).font_weight(FontWeight::SEMIBOLD).child(self.tr("settings.security")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child(self.tr("settings.credentials")))
                    .child(
                        glass_pill_button("probe-credentials", p, PillVariant::Glass, false)
                            .child(self.tr("settings.probe"))
                            .on_click(cx.listener(|this, _, _, cx| this.probe_credentials(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child(self.tr("settings.diagnostics")))
                    .child(
                        glass_pill_button("export-diagnostics", p, PillVariant::Glass, false)
                            .child(icons::icon(IconName::FileText, 12., p.text))
                            .child(self.tr("settings.diagnostics"))
                            .on_click(cx.listener(|this, _, _, cx| this.export_diagnostics(cx))),
                    ),
            );

        let about_card = glass_card(div().flex().items_center().justify_between().gap_4().p_5().w_full(), p)
            .child(
                div().flex().items_center().gap_3p5().min_w(px(0.)).child(icons::app_icon(44.)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .min_w(px(0.))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{} v{}", self.tr("app.title"), env!("CARGO_PKG_VERSION"))),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .truncate()
                                .child(format!("{}: {}", self.tr("settings.config_path"), config_path)),
                        ),
                ),
            )
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .bg(hsla(p.success.h, p.success.s, p.success.l, 0.14))
                    .border_1()
                    .border_color(hsla(p.success.h, p.success.s, p.success.l, 0.42))
                    .text_xs()
                    .text_color(p.success)
                    .flex_shrink_0()
                    .child(self.tr("settings.privacy")),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .px_1()
                    .py_1()
                    .w_full()
                    .child(div().text_2xl().font_weight(FontWeight::SEMIBOLD).child(self.tr("settings.title")))
                    .child(
                        glass_pill_button("settings-overview", p, PillVariant::Glass, false)
                            .child(icons::icon(IconName::ChevronLeft, 12., p.text))
                            .child(self.tr("nav.back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.request_navigation(PendingNavigation::ToOverview, window, cx);
                            })),
                    ),
            )
            .child(div().flex().items_stretch().gap_4().w_full().child(appearance_card).child(security_card))
            .child(about_card)
            .into_any_element()
    }
}
