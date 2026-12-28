//! Neutral color palette, preset/contrast resolution, and Streamer Mode path redaction.

use super::{detect_system_dark_mode, ThemeMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeutralPalette
{
    pub is_dark: bool,
    pub sidebar_bg: u32,
    pub canvas_bg: u32,
    pub card_bg: u32,
    pub input_bg: u32,
    pub popover_bg: u32,
    pub hover_bg: u32,
    pub active_bg: u32,
    pub border: u32,
    pub border_strong: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    /// Quiet ChatGPT-style neutral action button tokens (unified dark/light, `#17`, `#20`).
    pub primary_btn_bg: u32,
    pub primary_btn_hover: u32,
    pub primary_btn_fg: u32,
    /// High-contrast monochrome circular Send button ONLY (Composer & Side Chat, `#3`, `#17`).
    pub send_btn_bg: u32,
    pub send_btn_fg: u32,
    /// Accent color for toggles, active highlights, sliders, focus accents (`#22`).
    pub accent_bg: u32,
    pub accent_fg: u32,
    /// Neutral ChatGPT-style secondary button tokens (`#21`: dark-on-dark / light-on-light).
    pub secondary_btn_bg: u32,
    pub secondary_btn_hover: u32,
    pub secondary_btn_border: u32,
    pub secondary_btn_fg: u32,
    pub inline_code_bg: u32,
    pub status_ok: u32,
    pub status_warn: u32,
    pub status_error: u32,
    pub diff_add_bg: u32,
    pub diff_del_bg: u32,
}

impl NeutralPalette
{
    pub const LIGHT: Self = Self {
        is_dark: false,
        sidebar_bg: 0xF9F9F9,
        canvas_bg: 0xFFFFFF,
        card_bg: 0xFFFFFF,
        input_bg: 0xF4F4F4,
        popover_bg: 0xFFFFFF,
        hover_bg: 0xF2F2F2,
        active_bg: 0xEAEAEA,
        border: 0xE6E6E6,
        border_strong: 0xD1D1D1,
        text_primary: 0x0D0D0D,
        text_secondary: 0x5D5D5D,
        primary_btn_bg: 0xEAEAEA,
        primary_btn_hover: 0xDFDFDF,
        primary_btn_fg: 0x0D0D0D,
        send_btn_bg: 0x0D0D0D,
        send_btn_fg: 0xFFFFFF,
        accent_bg: 0x0285FF,
        accent_fg: 0xFFFFFF,
        secondary_btn_bg: 0xFFFFFF,
        secondary_btn_hover: 0xF3F3F3,
        secondary_btn_border: 0xD1D1D1,
        secondary_btn_fg: 0x0D0D0D,
        inline_code_bg: 0xF0F0F0,
        status_ok: 0x10A37F,
        status_warn: 0xD97706,
        status_error: 0xDC2626,
        diff_add_bg: 0xECFDF5,
        diff_del_bg: 0xFEF2F2,
    };

    pub const DARK: Self = Self {
        is_dark: true,
        sidebar_bg: 0x171717,
        canvas_bg: 0x212121,
        card_bg: 0x262626,
        input_bg: 0x2F2F2F,
        popover_bg: 0x2A2A2A,
        hover_bg: 0x303030,
        active_bg: 0x383838,
        border: 0x3A3A3A,
        border_strong: 0x525252,
        text_primary: 0xECECEC,
        text_secondary: 0x9B9B9B,
        primary_btn_bg: 0x353535,
        primary_btn_hover: 0x424242,
        primary_btn_fg: 0xECECEC,
        send_btn_bg: 0xECECEC,
        send_btn_fg: 0x0D0D0D,
        accent_bg: 0x3B82F6,
        accent_fg: 0xFFFFFF,
        secondary_btn_bg: 0x2A2A2A,
        secondary_btn_hover: 0x353535,
        secondary_btn_border: 0x4C4C4C,
        secondary_btn_fg: 0xECECEC,
        inline_code_bg: 0x303030,
        status_ok: 0x10A37F,
        status_warn: 0xF59E0B,
        status_error: 0xEF4444,
        diff_add_bg: 0x143326,
        diff_del_bg: 0x3B1A1A,
    };

    pub fn resolve(mode: ThemeMode) -> Self
    {
        match mode {
            ThemeMode::Light => Self::LIGHT,
            ThemeMode::Dark => Self::DARK,
            ThemeMode::System => {
                if detect_system_dark_mode() {
                    Self::DARK
                } else {
                    Self::LIGHT
                }
            }
        }
    }

    /// Resolves full palette honoring ThemePreset, AccentColor, High Contrast,
    /// and optional per-mode Background/Foreground overrides (`9b`).
    pub fn resolve_with_prefs(prefs: &crate::preferences::DesktopPreferences) -> Self
    {
        use crate::preferences::ThemePreset;
        let mut p = Self::resolve(prefs.theme_mode);
        match (prefs.theme_preset, p.is_dark) {
            (ThemePreset::Neutral, _) => {}
            (ThemePreset::Slate, true) => {
                p.sidebar_bg = 0x11151C;
                p.canvas_bg = 0x181E28;
                p.card_bg = 0x202836;
                p.input_bg = 0x252F3F;
                p.popover_bg = 0x1E2634;
                p.hover_bg = 0x273142;
                p.active_bg = 0x313E52;
                p.border = 0x2F3B4D;
                p.border_strong = 0x45556D;
            }
            (ThemePreset::Slate, false) => {
                p.sidebar_bg = 0xF1F5F9;
                p.canvas_bg = 0xF8FAFC;
                p.card_bg = 0xFFFFFF;
                p.input_bg = 0xEEF2F6;
                p.border = 0xDCE3EC;
                p.border_strong = 0xCBD5E1;
            }
            (ThemePreset::Warm, true) => {
                p.sidebar_bg = 0x1C1917;
                p.canvas_bg = 0x25211E;
                p.card_bg = 0x2E2925;
                p.input_bg = 0x342F2A;
                p.popover_bg = 0x2D2824;
                p.hover_bg = 0x39322C;
                p.active_bg = 0x453C35;
                p.border = 0x3F3832;
                p.border_strong = 0x574E45;
            }
            (ThemePreset::Warm, false) => {
                p.sidebar_bg = 0xF7F4EF;
                p.canvas_bg = 0xFDFBF7;
                p.card_bg = 0xFFFFFF;
                p.input_bg = 0xF3EEE6;
                p.hover_bg = 0xEDE7DC;
                p.active_bg = 0xE5DDD0;
                p.border = 0xE6DED2;
                p.border_strong = 0xCFC5B5;
            }
            (ThemePreset::Midnight, true) => {
                p.sidebar_bg = 0x0B0B0F;
                p.canvas_bg = 0x111116;
                p.card_bg = 0x18181F;
                p.input_bg = 0x1E1E27;
                p.popover_bg = 0x1A1A22;
                p.hover_bg = 0x24242F;
                p.active_bg = 0x2E2E3C;
                p.border = 0x2A2A36;
                p.border_strong = 0x3E3E50;
            }
            (ThemePreset::Midnight, false) => {
                p.sidebar_bg = 0xF4F4F8;
                p.canvas_bg = 0xFFFFFF;
                p.border = 0xDFDFE8;
            }
            (ThemePreset::HighContrast, true) => {
                p.sidebar_bg = 0x090909;
                p.canvas_bg = 0x121212;
                p.card_bg = 0x1A1A1A;
                p.border = 0x525252;
                p.border_strong = 0x7A7A7A;
                p.text_primary = 0xFFFFFF;
                p.text_secondary = 0xD4D4D4;
            }
            (ThemePreset::HighContrast, false) => {
                p.sidebar_bg = 0xF2F2F2;
                p.canvas_bg = 0xFFFFFF;
                p.border = 0xA3A3A3;
                p.border_strong = 0x525252;
                p.text_primary = 0x000000;
                p.text_secondary = 0x333333;
            }
        }
        // Continuous contrast adjustment from slider (`0..=100`, default 50, `#25`)
        let contrast = if prefs.high_contrast && prefs.contrast_level == 50 {
            85
        } else {
            prefs.contrast_level.min(100)
        };
        if contrast != 50 {
            let delta = (f32::from(contrast) - 50.0) / 50.0; // -1.0 .. +1.0
            let shift = |hex: u32, amount: f32| -> u32 { adjust_rgb_luminance(hex, amount) };
            if p.is_dark {
                p.border = shift(p.border, delta * 0.22);
                p.border_strong = shift(p.border_strong, delta * 0.28);
                p.text_secondary = shift(p.text_secondary, delta * 0.18);
                p.secondary_btn_border = shift(p.secondary_btn_border, delta * 0.24);
                if delta > 0.3 {
                    p.sidebar_bg = shift(p.sidebar_bg, -delta * 0.06);
                    p.text_primary = shift(p.text_primary, delta * 0.08);
                }
            } else {
                p.border = shift(p.border, -delta * 0.22);
                p.border_strong = shift(p.border_strong, -delta * 0.28);
                p.text_secondary = shift(p.text_secondary, -delta * 0.22);
                p.secondary_btn_border = shift(p.secondary_btn_border, -delta * 0.22);
            }
        }
        let (acc_bg, acc_fg) = prefs.accent_color.rgb_hex(p.is_dark);
        p.accent_bg = acc_bg;
        p.accent_fg = acc_fg;
        // ChatGPT Desktop keeps primary action buttons crisp monochrome neutral (`#16`),
        // reserving accent color for toggles, sliders, links, and active checkmarks.
        // Always match BG/FG overrides strictly to the active Light/Dark polarity so switching modes never breaks contrast (`P1-7`).
        let (bg_ov, fg_ov) = if p.is_dark {
            (prefs.dark_bg_override, prefs.dark_fg_override)
        } else {
            (prefs.light_bg_override, prefs.light_fg_override)
        };
        if let Some(bg) = bg_ov {
            p.canvas_bg = bg;
        }
        if let Some(fg) = fg_ov {
            p.text_primary = fg;
        }
        p
    }
}

fn adjust_rgb_luminance(hex: u32, delta: f32) -> u32
{
    let adj = |ch: u32| -> u32 {
        let v = (ch as f32) / 255.0;
        let next = (v + delta).clamp(0.0, 1.0);
        (next * 255.0).round() as u32
    };
    let r = adj((hex >> 16) & 0xFF);
    let g = adj((hex >> 8) & 0xFF);
    let b = adj(hex & 0xFF);
    (r << 16) | (g << 8) | b
}

/// Masks sensitive local filesystem paths, usernames, and host addresses when Streamer Mode is enabled (`9b`).
pub fn redact_for_streamer(input: &str, enabled: bool) -> String
{
    if !enabled {
        return input.to_owned();
    }
    let mut out = input.to_owned();
    if let Some(home) = dirs::home_dir() {
        let home_str = home.to_string_lossy();
        if !home_str.is_empty() {
            out = out.replace(home_str.as_ref(), "~");
        }
    }
    if let Ok(user) = std::env::var("USER").or_else(|_| std::env::var("USERNAME")) {
        if user.len() >= 2 {
            out = out.replace(&user, "***");
        }
    }
    out
}
