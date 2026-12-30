//! Global `gpui-kit` `Theme` synchronization from `NeutralPalette` and user preferences.

use std::time::Duration;

use gpui_kit::component::theme::{Theme, ThemeMode as KitThemeMode};
use gpui_kit::{hsla, px, rgb, Hsla, SharedString};

use super::{resolve_code_block_theme, system_font_config, NeutralPalette};

/// Synchronizes `gpui-kit`'s global `Theme` (mode, colors, fonts, syntax highlighter, inputs, scrollbars, and motion)
/// with our `NeutralPalette` so `Input`, `Textarea`, `TextView`, `Slider`, `ColorPicker`, and `Diff`
/// match ChatGPT Light & Dark modes (`#3`, `#13`, `#14`, `#15`, `#16`).
pub fn apply_gpui_theme(
    p: NeutralPalette,
    code_block_theme: crate::preferences::CodeBlockTheme,
    reduce_motion: bool,
    custom_ui_font: Option<&str>,
    mono_font: &str,
    code_font_px: f32,
    cx: &mut gpui_kit::App,
)
{
    let target_mode = if p.is_dark { KitThemeMode::Dark } else { KitThemeMode::Light };
    if Theme::global(cx).mode != target_mode {
        Theme::change(target_mode, None, cx);
    }

    let c = |hex: u32| -> Hsla { rgb(hex).into() };
    let font_cfg = system_font_config();
    let code_surface = resolve_code_block_theme(code_block_theme, p.is_dark);
    let hl_theme = code_surface.highlight_theme;

    Theme::update(cx, |theme| {
        if let Some(custom) = custom_ui_font.map(str::trim).filter(|s| !s.is_empty()) {
            theme.font_family = SharedString::from(custom.to_owned());
        } else if let Some(primary) = &font_cfg.primary {
            theme.font_family = SharedString::from(primary.clone());
        } else if let Some(cjk) = &font_cfg.cjk_fallback {
            theme.font_family = SharedString::from(cjk.clone());
        }
        if !mono_font.trim().is_empty() {
            theme.mono_font_family = SharedString::from(mono_font.trim().to_owned());
        }
        theme.mono_font_size = px(code_font_px.clamp(10.0, 20.0));
        theme.highlight_theme = hl_theme.clone();

        theme.radius = px(8.);
        theme.radius_lg = px(14.);
        theme.focus_ring = false;

        theme.colors.background = c(p.canvas_bg);
        theme.tokens.background = c(p.canvas_bg).into();
        theme.colors.window_border = c(p.border_strong);
        theme.colors.foreground = c(p.text_primary);
        theme.colors.muted = c(p.sidebar_bg);
        theme.colors.muted_foreground = c(p.text_secondary);
        theme.colors.border = c(p.border);
        theme.colors.input = c(p.border_strong);
        theme.colors.ring = c(p.accent_bg);
        theme.colors.link = c(p.accent_bg);
        theme.colors.link_hover = c(p.accent_bg);
        theme.colors.table_head = c(p.sidebar_bg);
        theme.colors.table_head_foreground = c(p.text_primary);
        theme.colors.table_hover = c(p.hover_bg);
        theme.colors.caret = c(p.text_primary);
        theme.colors.selection = if p.is_dark {
            hsla(210. / 360., 0.72, 0.56, 0.34)
        } else {
            hsla(210. / 360., 0.90, 0.50, 0.22)
        };

        theme.colors.primary = c(p.accent_bg);
        theme.colors.primary_foreground = c(p.accent_fg);
        theme.colors.primary_hover = c(p.accent_bg);
        theme.colors.primary_active = c(p.accent_bg);

        theme.colors.secondary = c(p.secondary_btn_bg);
        theme.colors.secondary_foreground = c(p.secondary_btn_fg);
        theme.colors.secondary_hover = c(p.secondary_btn_hover);
        theme.colors.secondary_active = c(p.active_bg);

        theme.colors.accent = c(p.inline_code_bg);
        theme.colors.accent_foreground = c(p.text_primary);

        theme.colors.popover = c(p.popover_bg);
        theme.colors.popover_foreground = c(p.text_primary);

        theme.colors.list = c(p.sidebar_bg);
        theme.colors.list_hover = c(p.hover_bg);
        theme.colors.list_active = c(p.active_bg);
        theme.colors.list_active_border = c(p.border_strong);

        theme.colors.danger = c(p.status_error);
        theme.colors.warning = c(p.status_warn);
        theme.colors.success = c(p.status_ok);

        theme.colors.scrollbar = if p.is_dark { hsla(0., 0., 1., 0.05) } else { hsla(0., 0., 0., 0.04) };
        theme.colors.scrollbar_thumb = if p.is_dark { hsla(0., 0., 0.78, 0.42) } else { hsla(0., 0., 0.25, 0.36) };
        theme.colors.scrollbar_thumb_hover = if p.is_dark { hsla(0., 0., 0.88, 0.65) } else { hsla(0., 0., 0.20, 0.58) };

        if reduce_motion {
            theme.motion.duration_fast = Duration::ZERO;
            theme.motion.duration_normal = Duration::ZERO;
            theme.motion.duration_slow = Duration::ZERO;
        } else {
            theme.motion.duration_fast = Duration::from_millis(120);
            theme.motion.duration_normal = Duration::from_millis(180);
            theme.motion.duration_slow = Duration::from_millis(240);
        }
    });
}
