//! Minimal Codex / ChatGPT neutral design tokens, bundled Nerd Font & system CJK font
//! resolution, continuous contrast adjustment, and full `gpui-kit` Theme synchronization.

#[cfg(feature = "gui")]
mod code_themes;
mod fonts;
#[cfg(feature = "gui")]
mod gpui_sync;
mod palette;

use serde::{Deserialize, Serialize};

#[cfg(feature = "gui")]
pub use code_themes::{resolve_code_block_theme, CodeBlockSurface};
#[cfg(feature = "gui")]
pub use fonts::register_bundled_fonts;
#[cfg(test)]
use fonts::{parse_kde_font_family, parse_pango_font_family, parse_pango_font_size_pt};
pub use fonts::{resolve_default_cjk_font, resolve_default_mono_font, system_font_config, SystemFontConfig};
#[cfg(feature = "gui")]
pub use gpui_sync::apply_gpui_theme;
pub use palette::{redact_for_streamer, NeutralPalette};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode
{
    #[default]
    System,
    Light,
    Dark,
}

pub fn is_niri_compositor() -> bool
{
    #[cfg(target_os = "linux")]
    {
        std::env::var("XDG_CURRENT_DESKTOP").map(|v| v.to_ascii_lowercase().contains("niri")).unwrap_or(false) || std::env::var_os("NIRI_SOCKET").is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub fn detect_system_dark_mode() -> bool
{
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                if text.contains("prefer-dark") {
                    return true;
                }
                if text.contains("default") || text.contains("prefer-light") {
                    return false;
                }
            }
        }
        false
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
            .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("dark"))
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = std::process::Command::new("reg");
        cmd.args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "/v", "AppsUseLightTheme"])
            .creation_flags(CREATE_NO_WINDOW);
        cmd.output()
            .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("0x0"))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn parses_pango_and_kde_font_names_cleanly()
    {
        assert_eq!(parse_pango_font_family("'PingFang SC 11'"), Some("PingFang SC".into()));
        assert_eq!(parse_pango_font_family("Noto Sans CJK SC Regular 10.5"), Some("Noto Sans CJK SC".into()));
        assert_eq!(parse_pango_font_family("Inter Semi-Bold 11"), Some("Inter".into()));
        assert_eq!(parse_pango_font_size_pt("'PingFang SC 11'"), Some(11.0));
        assert_eq!(parse_pango_font_size_pt("Noto Sans CJK SC Regular 10.5pt"), Some(10.5));
        assert_eq!(parse_kde_font_family("PingFang SC,11,-1,5,50,0,0,0,0,0"), Some("PingFang SC".into()));
    }

    #[test]
    fn resolves_preferred_maple_mono_nerd_font_and_cjk_fallback()
    {
        let fonts = vec![
            "DejaVu Sans".into(),
            "Maple Mono Normal NL NF".into(),
            "Maple Mono Normal NL NF CN".into(),
            "Noto Sans CJK SC".into(),
        ];
        assert_eq!(resolve_default_mono_font(&fonts), "Maple Mono Normal NL NF CN");
        assert_eq!(resolve_default_cjk_font(&fonts).as_deref(), Some("Noto Sans CJK SC"));

        let minimal = vec!["DejaVu Sans".into()];
        assert_eq!(resolve_default_mono_font(&minimal), "Maple Mono Normal NL NF CN");
    }
}
