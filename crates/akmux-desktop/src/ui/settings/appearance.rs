//! Settings → Appearance (`#21`–`#25`):
//! - Dropdown selectors for Color Mode, Theme Preset, Accent Color (with live dot), Reduce Motion, Font Weight, Diff Markers
//! - Searchable System Font Dropdowns (defaulting to "系统默认" + all installed OS fonts) for Interface, Content, and Code fonts (`#24`)
//! - Separate Background & Foreground rows with live `ColorPicker` (auto-applies with zero redundant Save/Reset buttons, `#23`)
//! - Continuous Contrast `Slider` (`0–100`, `#25`).

use gpui_kit::assets::IconName;
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::slider::Slider;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n;
#[cfg(target_os = "linux")]
use crate::preferences::WindowTitlebarStyle;
use crate::preferences::{format_hex_rgb, AccentColor, DiffMarkerStyle, ReduceMotionMode, ThemePreset, UiFontWeight};
use crate::theme::{NeutralPalette, ThemeMode};
use crate::ui::icons::lucide;
use crate::ui::AkironMuxApp;

fn icon_stepper_btn(id: &'static str, icon: IconName, p: NeutralPalette, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div>
{
    div()
        .id(id)
        .w_8()
        .h_8()
        .rounded_lg()
        .cursor_pointer()
        .flex_shrink_0()
        .bg(rgb(p.secondary_btn_bg))
        .border_1()
        .border_color(rgb(p.secondary_btn_border))
        .hover(move |s| s.bg(rgb(p.secondary_btn_hover)))
        .flex()
        .items_center()
        .justify_center()
        .on_click(on_click)
        .child(lucide(icon, 13., p.secondary_btn_fg))
}

impl AkironMuxApp
{
    pub(super) fn render_settings_appearance(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let prefs = &self.state.preferences;

        let color_mode_label = match prefs.theme_mode {
            ThemeMode::System => i18n::text(lang, "set.gen.theme_system"),
            ThemeMode::Light => i18n::text(lang, "set.gen.theme_light"),
            ThemeMode::Dark => i18n::text(lang, "set.gen.theme_dark"),
        };
        let preset_label = match prefs.theme_preset {
            ThemePreset::Neutral => i18n::text(lang, "set.app.preset_neutral"),
            ThemePreset::Slate => i18n::text(lang, "set.app.preset_slate"),
            ThemePreset::Warm => i18n::text(lang, "set.app.preset_warm"),
            ThemePreset::Midnight => i18n::text(lang, "set.app.preset_midnight"),
            ThemePreset::HighContrast => i18n::text(lang, "set.app.preset_hc"),
        };
        let code_theme_label = prefs.code_block_theme.display_name(lang);
        let code_theme_dot = prefs.code_block_theme.preview_swatch_hex(p.is_dark);
        let (accent_label, accent_dot) = match prefs.accent_color {
            AccentColor::Default => (i18n::text(lang, "set.app.accent_default"), AccentColor::Default.rgb_hex(p.is_dark).0),
            AccentColor::Blue => (i18n::text(lang, "set.app.accent_blue"), AccentColor::Blue.rgb_hex(p.is_dark).0),
            AccentColor::Emerald => (i18n::text(lang, "set.app.accent_emerald"), AccentColor::Emerald.rgb_hex(p.is_dark).0),
            AccentColor::Violet => (i18n::text(lang, "set.app.accent_violet"), AccentColor::Violet.rgb_hex(p.is_dark).0),
            AccentColor::Amber => (i18n::text(lang, "set.app.accent_amber"), AccentColor::Amber.rgb_hex(p.is_dark).0),
            AccentColor::Rose => (i18n::text(lang, "set.app.accent_rose"), AccentColor::Rose.rgb_hex(p.is_dark).0),
        };
        let reduce_label = match prefs.reduce_motion_mode {
            ReduceMotionMode::System => i18n::text(lang, "set.gen.theme_system"),
            ReduceMotionMode::On => i18n::text(lang, "state.on"),
            ReduceMotionMode::Off => i18n::text(lang, "state.off"),
        };
        let weight_label = match prefs.ui_font_weight {
            UiFontWeight::Regular => i18n::text(lang, "set.app.weight_reg"),
            UiFontWeight::Medium => i18n::text(lang, "set.app.weight_med"),
            UiFontWeight::Semibold => i18n::text(lang, "set.app.weight_semi"),
        };
        let diff_marker_label = match prefs.diff_marker_style {
            DiffMarkerStyle::Minimal => i18n::text(lang, "set.app.diff_min"),
            DiffMarkerStyle::Classic | DiffMarkerStyle::ColorBar => i18n::text(lang, "set.app.diff_bar"),
        };

        let ui_font_label = if prefs.ui_font_family.trim().is_empty() {
            i18n::text(lang, "set.app.system_default").to_owned()
        } else {
            prefs.ui_font_family.clone()
        };
        let content_font_label = if prefs.content_font_same_as_ui || prefs.content_font_family.trim().is_empty() {
            i18n::text(lang, "set.app.same_as_ui").to_owned()
        } else {
            prefs.content_font_family.clone()
        };
        let code_font_label = if prefs.code_font_family.trim().is_empty() {
            format!("{} ({})", i18n::text(lang, "set.app.system_default"), self.resolved_mono_font)
        } else {
            prefs.code_font_family.clone()
        };
        let terminal_font_label = if prefs.terminal_font_family.trim().is_empty() {
            i18n::text(lang, "set.app.same_as_code").to_owned()
        } else {
            prefs.terminal_font_family.clone()
        };

        let cur_bg_hex = format_hex_rgb(p.canvas_bg);
        let cur_fg_hex = format_hex_rgb(p.text_primary);

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_primary))
                    .child(i18n::text(lang, "settings.appearance")),
            )
            // ---- Visual Style (`#21`, `#23`, `#24`) ----
            .child(self.settings_section_heading(i18n::text(lang, "set.app.visual_style"), p))
            .child(
                self.settings_card(p)
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.color_mode"),
                        i18n::text(lang, "set.gen.theme_desc"),
                        self.dropdown_trigger("dd-theme-mode", "theme_mode", color_mode_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.theme_preset"),
                        i18n::text(lang, "set.app.theme_preset_desc"),
                        self.dropdown_trigger("dd-theme-preset", "theme_preset", preset_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.code_theme"),
                        i18n::text(lang, "set.app.code_theme_desc"),
                        self.dropdown_trigger("dd-code-theme", "code_block_theme", code_theme_label.to_owned(), Some(code_theme_dot), false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.accent"),
                        i18n::text(lang, "set.app.accent_desc"),
                        self.dropdown_trigger("dd-accent", "accent_color", accent_label.to_owned(), Some(accent_dot), false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    // Separate Background color row — live ColorPicker, zero Save/Reset clutter (`#23`)
                    .child(
                        self.setting_row(
                            i18n::text(lang, "set.app.background"),
                            i18n::text(lang, "set.app.background_desc"),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(cur_bg_hex))
                                .child(ColorPicker::new(&self.bg_color_picker).anchor(Anchor::TopRight)),
                            p,
                        ),
                    )
                    .child(self.setting_divider(p))
                    // Separate Foreground color row — live ColorPicker, zero Save/Reset clutter (`#23`)
                    .child(
                        self.setting_row(
                            i18n::text(lang, "set.app.foreground"),
                            i18n::text(lang, "set.app.foreground_desc"),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().text_xs().text_color(rgb(p.text_secondary)).child(cur_fg_hex))
                                .child(ColorPicker::new(&self.fg_color_picker).anchor(Anchor::TopRight)),
                            p,
                        ),
                    )
                    .child(self.setting_divider(p))
                    // Searchable System Font dropdown (`#24`)
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.ui_font"),
                        i18n::text(lang, "set.app.ui_font_desc"),
                        self.dropdown_trigger("dd-ui-font", "ui_font", ui_font_label, None, true, p, cx),
                        p,
                    )),
            )
            // ---- Advanced (`#21`, `#24`, `#25`) ----
            .child(self.settings_section_heading(i18n::text(lang, "set.app.advanced"), p))
            .child(
                self.settings_card(p)
                    .child(
                        self.setting_row(
                            i18n::text(lang, "set.app.ui_font_size"),
                            i18n::text(lang, "set.app.ui_font_size_desc"),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon_stepper_btn(
                                    "uif-dec",
                                    IconName::Minus,
                                    p,
                                    cx.listener(|t, _, _, cx| {
                                        t.state.update_preferences(|pr| pr.ui_font_size_px = pr.ui_font_size_px.saturating_sub(1).max(12));
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .w(px(36.))
                                        .text_center()
                                        .text_xs()
                                        .text_color(rgb(p.text_primary))
                                        .child(format!("{}px", prefs.ui_font_size_px)),
                                )
                                .child(icon_stepper_btn(
                                    "uif-inc",
                                    IconName::Plus,
                                    p,
                                    cx.listener(|t, _, _, cx| {
                                        t.state.update_preferences(|pr| pr.ui_font_size_px = (pr.ui_font_size_px + 1).min(18));
                                        cx.notify();
                                    }),
                                )),
                            p,
                        ),
                    )
                    .child(self.setting_divider(p))
                    .child(
                        self.setting_row(
                            i18n::text(lang, "set.app.code_font_size"),
                            i18n::text(lang, "set.app.code_font_size_desc"),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon_stepper_btn(
                                    "cdf-dec",
                                    IconName::Minus,
                                    p,
                                    cx.listener(|t, _, _, cx| {
                                        t.state.update_preferences(|pr| pr.code_font_size_px = pr.code_font_size_px.saturating_sub(1).max(11));
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .w(px(36.))
                                        .text_center()
                                        .text_xs()
                                        .text_color(rgb(p.text_primary))
                                        .child(format!("{}px", prefs.code_font_size_px)),
                                )
                                .child(icon_stepper_btn(
                                    "cdf-inc",
                                    IconName::Plus,
                                    p,
                                    cx.listener(|t, _, _, cx| {
                                        t.state.update_preferences(|pr| pr.code_font_size_px = (pr.code_font_size_px + 1).min(18));
                                        cx.notify();
                                    }),
                                )),
                            p,
                        ),
                    )
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.gen.reduce_motion"),
                        i18n::text(lang, "set.gen.reduce_motion_desc"),
                        self.dropdown_trigger("dd-reduce-motion", "reduce_motion", reduce_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.separate_modes"),
                        i18n::text(lang, "set.app.separate_modes_desc"),
                        self.toggle_btn(
                            "tg-sep-ld",
                            prefs.separate_light_dark,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.separate_light_dark = !pr.separate_light_dark);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.font_weight"),
                        i18n::text(lang, "set.app.font_weight_desc"),
                        self.dropdown_trigger("dd-font-weight", "ui_font_weight", weight_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.content_font"),
                        i18n::text(lang, "set.app.content_font_desc"),
                        self.dropdown_trigger("dd-content-font", "content_font", content_font_label, None, true, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.code_font"),
                        i18n::text(lang, "set.app.code_font_size_desc"),
                        self.dropdown_trigger("dd-code-font", "code_font", code_font_label, None, true, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.terminal_font"),
                        i18n::text(lang, "set.app.terminal_font_desc"),
                        self.dropdown_trigger("dd-terminal-font", "terminal_font", terminal_font_label, None, true, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(
                        self.setting_row(
                            i18n::pick(lang, "终端字号", "Terminal Font Size"),
                            i18n::pick(
                                lang,
                                "调整侧边栏终端字体大小（终端内也支持 Ctrl+ / Ctrl- / Ctrl+0 缩放）",
                                "Adjust sidebar terminal font size (also supports Ctrl+ / Ctrl- / Ctrl+0 in terminal)",
                            ),
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon_stepper_btn(
                                    "trmf-dec",
                                    IconName::Minus,
                                    p,
                                    cx.listener(|t, _, _, cx| {
                                        t.state
                                            .update_preferences(|pr| pr.terminal_font_size_px = pr.terminal_font_size_px.saturating_sub(1).max(10));
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .w(px(36.))
                                        .text_center()
                                        .text_xs()
                                        .text_color(rgb(p.text_primary))
                                        .child(format!("{}px", prefs.terminal_font_size_px)),
                                )
                                .child(icon_stepper_btn(
                                    "trmf-inc",
                                    IconName::Plus,
                                    p,
                                    cx.listener(|t, _, _, cx| {
                                        t.state.update_preferences(|pr| pr.terminal_font_size_px = (pr.terminal_font_size_px + 1).min(24));
                                        cx.notify();
                                    }),
                                )),
                            p,
                        ),
                    )
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.translucent_sidebar"),
                        i18n::text(lang, "set.app.translucent_sidebar_desc"),
                        self.toggle_btn(
                            "tg-translucent-sb",
                            prefs.translucent_sidebar,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.translucent_sidebar = !pr.translucent_sidebar);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .when(cfg!(target_os = "linux"), |el| {
                        #[cfg(target_os = "linux")]
                        {
                            let tb_label = match prefs.window_titlebar_style {
                                WindowTitlebarStyle::Native => i18n::pick(lang, "系统原生（默认）", "System Native (Default)"),
                                WindowTitlebarStyle::Custom => i18n::pick(lang, "集成标题栏（内嵌右上角）", "Integrated (Client-Side)"),
                            };
                            el.child(self.setting_divider(p)).child(self.setting_row(
                                i18n::pick(lang, "窗口标题栏样式", "Window Titlebar Style"),
                                i18n::pick(
                                    lang,
                                    "选择系统/合成器原生窗口装饰（SSD）或内嵌右上角自定义按钮（CSD）；装饰模式将在重新打开窗口时生效",
                                    "Choose system/compositor decorations (SSD) or integrated top-right controls (CSD); frame mode applies on window reopen",
                                ),
                                self.dropdown_trigger("dd-window-titlebar", "window_titlebar_style", tb_label.to_owned(), None, false, p, cx),
                                p,
                            ))
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            el
                        }
                    })
                    .child(self.setting_divider(p))
                    // Continuous Contrast Slider (`#25`)
                    .child(
                        self.setting_row(
                            i18n::text(lang, "set.app.contrast"),
                            i18n::text(lang, "set.app.contrast_desc"),
                            div()
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .child(div().w(px(148.)).child(Slider::new(&self.contrast_slider)))
                                .child(
                                    div()
                                        .w(px(34.))
                                        .text_right()
                                        .text_xs()
                                        .text_color(rgb(p.text_secondary))
                                        .child(format!("{}%", prefs.contrast_level)),
                                ),
                            p,
                        ),
                    )
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.streamer_mode"),
                        i18n::text(lang, "set.app.streamer_mode_desc"),
                        self.toggle_btn(
                            "tg-streamer-mode",
                            prefs.streamer_mode,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.streamer_mode = !pr.streamer_mode);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.diff_markers"),
                        i18n::text(lang, "set.app.diff_markers_desc"),
                        self.dropdown_trigger("dd-diff-markers", "diff_markers", diff_marker_label.to_owned(), None, false, p, cx),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.pointer_cursor"),
                        i18n::text(lang, "set.app.pointer_cursor_desc"),
                        self.toggle_btn(
                            "tg-pointer-cursor",
                            prefs.use_pointer_cursor,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.use_pointer_cursor = !pr.use_pointer_cursor);
                                cx.notify();
                            }),
                        ),
                        p,
                    ))
                    .child(self.setting_divider(p))
                    .child(self.setting_row(
                        i18n::text(lang, "set.app.spell_check"),
                        i18n::text(lang, "set.app.spell_check_desc"),
                        self.toggle_btn(
                            "tg-spell-check",
                            prefs.spell_check,
                            p,
                            cx.listener(|t, _, _, cx| {
                                t.state.update_preferences(|pr| pr.spell_check = !pr.spell_check);
                                cx.notify();
                            }),
                        ),
                        p,
                    )),
            )
    }
}
