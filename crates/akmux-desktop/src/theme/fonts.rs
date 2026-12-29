//! Bundled Nerd Font registration and OS/CJK/monospace font detection.

#[cfg(feature = "gui")]
use std::borrow::Cow;
#[cfg(feature = "gui")]
use std::io::Read;
use std::sync::OnceLock;

/// Bundled Nerd Font + CJK fallback (`Maple Mono Normal NL NF CN`, SIL OFL 1.1, gzipped).
#[cfg(feature = "gui")]
const BUNDLED_NERD_CN_FONT_GZ: &[u8] = include_bytes!("../../../../assets/fonts/MapleMonoNormalNL-NF-CN-Regular.ttf.gz");

/// Registers the bundled Maple Mono NF CN font with GPUI so code blocks, terminals, CJK text,
/// and Nerd Font icons render reliably everywhere (`#13`).
#[cfg(feature = "gui")]
pub fn register_bundled_fonts(cx: &mut gpui_kit::App)
{
    let mut decoder = flate2::read::GzDecoder::new(BUNDLED_NERD_CN_FONT_GZ);
    let mut ttf = Vec::new();
    if decoder.read_to_end(&mut ttf).is_ok() && !ttf.is_empty() {
        let _ = cx.text_system().add_fonts(vec![Cow::Owned(ttf)]);
    }
}

/// Resolves the best default monospace/Nerd Font family from installed fonts (`#7`, `#13`):
/// prefers `Maple Mono Normal NL NF CN` (bundled) → `Maple Mono Normal NL NF` → other Nerd Fonts → monospace.
pub fn resolve_default_mono_font(installed_fonts: &[String]) -> String
{
    const PREFERRED: &[&str] = &[
        "Maple Mono Normal NL NF CN",
        "Maple Mono Normal NL NF",
        "Maple Mono NF CN",
        "Maple Mono NF",
        "CaskaydiaMono Nerd Font",
        "JetBrainsMono Nerd Font",
        "FiraCode Nerd Font",
    ];
    for cand in PREFERRED {
        if let Some(exact) = installed_fonts.iter().find(|f| f.eq_ignore_ascii_case(cand)) {
            return exact.clone();
        }
    }
    if let Some(nf) = installed_fonts.iter().find(|f| {
        let l = f.to_ascii_lowercase();
        l.contains("maple mono") || l.contains("nerd font") || l.contains(" nf")
    }) {
        return nf.clone();
    }
    "Maple Mono Normal NL NF CN".to_owned()
}

/// Resolves the preferred CJK fallback font family, prioritizing `Noto Sans CJK SC` (`#13`).
pub fn resolve_default_cjk_font(installed_fonts: &[String]) -> Option<String>
{
    const PREFERRED: &[&str] = &["Noto Sans CJK SC", "PingFang SC", "Microsoft YaHei UI", "Source Han Sans SC", "WenQuanYi Micro Hei"];
    for cand in PREFERRED {
        if installed_fonts.iter().any(|f| f.eq_ignore_ascii_case(cand)) {
            return Some((*cand).to_owned());
        }
    }
    system_font_config().cjk_fallback.clone()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemFontConfig
{
    pub primary: Option<String>,
    pub cjk_fallback: Option<String>,
    /// System UI font point size detected from GTK/GNOME/KDE (default 10.5pt -> ~14px).
    pub system_font_pt: Option<f32>,
    /// OS text scaling factor (`text-scaling-factor` on GNOME/GTK; 1.0 by default).
    pub text_scale_factor: f32,
}

impl SystemFontConfig
{
    /// Computes an effective GPUI `rem_size` (default 16.0px) synchronized with the OS
    /// font point size, text scaling factor, and user-chosen base UI font size.
    pub fn effective_rem_px(&self, user_ui_font_px: f32) -> f32
    {
        let pt_scale = self.system_font_pt.map(|pt| (pt / 10.0).clamp(0.95, 1.45)).unwrap_or(1.0);
        let text_scale = if self.text_scale_factor > 0.5 { self.text_scale_factor.clamp(0.8, 2.5) } else { 1.0 };
        let user_scale = (user_ui_font_px / 14.0).clamp(0.85, 1.6);
        (16.0 * pt_scale * text_scale * user_scale).clamp(13.5, 28.0)
    }
}

pub fn system_font_config() -> &'static SystemFontConfig
{
    static CONFIG: OnceLock<SystemFontConfig> = OnceLock::new();
    CONFIG.get_or_init(detect_system_font_config)
}

#[cfg(target_os = "linux")]
fn detect_system_font_config() -> SystemFontConfig
{
    let raw_spec = detect_gsettings_font_raw().or_else(detect_gtk_ini_font_raw);
    let system_font_pt = raw_spec.as_deref().and_then(parse_pango_font_size_pt).or_else(detect_kde_font_size_pt);
    let primary = raw_spec
        .as_deref()
        .and_then(parse_pango_font_family)
        .or_else(detect_kde_font)
        .or_else(|| fc_match_family("sans-serif:weight=regular"))
        .or_else(|| fc_match_family("sans-serif"));
    let cjk_fallback = fc_match_family("Noto Sans CJK SC:weight=regular")
        .filter(|f| f.to_ascii_lowercase().contains("noto"))
        .or_else(|| fc_match_family("sans-serif:lang=zh-cn:weight=regular"))
        .or_else(|| fc_match_family("sans-serif:lang=zh-cn"))
        .filter(|cjk| primary.as_deref() != Some(cjk.as_str()));
    let text_scale_factor = detect_linux_text_scale_factor();
    SystemFontConfig {
        primary,
        cjk_fallback,
        system_font_pt,
        text_scale_factor,
    }
}

#[cfg(target_os = "macos")]
fn detect_system_font_config() -> SystemFontConfig
{
    SystemFontConfig {
        primary: Some(".AppleSystemUIFont".into()),
        cjk_fallback: Some("PingFang SC".into()),
        system_font_pt: Some(10.5),
        text_scale_factor: 1.0,
    }
}

#[cfg(target_os = "windows")]
fn detect_system_font_config() -> SystemFontConfig
{
    SystemFontConfig {
        primary: Some("Segoe UI".into()),
        cjk_fallback: Some("Microsoft YaHei UI".into()),
        system_font_pt: Some(10.5),
        text_scale_factor: 1.0,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn detect_system_font_config() -> SystemFontConfig
{
    SystemFontConfig {
        text_scale_factor: 1.0,
        ..Default::default()
    }
}

#[cfg(target_os = "linux")]
fn detect_gsettings_font_raw() -> Option<String>
{
    let out = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "font-name"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(target_os = "linux")]
fn detect_linux_text_scale_factor() -> f32
{
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "text-scaling-factor"])
        .output()
    {
        if out.status.success() {
            if let Ok(val) = String::from_utf8_lossy(&out.stdout).trim().parse::<f32>() {
                if val.is_finite() && (0.6..=3.0).contains(&val) {
                    return val;
                }
            }
        }
    }
    if let Ok(raw) = std::env::var("AKMUX_UI_SCALE") {
        if let Ok(val) = raw.trim().parse::<f32>() {
            if val.is_finite() && (0.6..=3.0).contains(&val) {
                return val;
            }
        }
    }
    1.0
}

#[cfg(target_os = "linux")]
fn xdg_config_home() -> Option<std::path::PathBuf>
{
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
}

#[cfg(target_os = "linux")]
fn detect_gtk_ini_font_raw() -> Option<String>
{
    let config_dir = xdg_config_home()?;
    for rel in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
        let Ok(contents) = std::fs::read_to_string(config_dir.join(rel)) else {
            continue;
        };
        let mut in_settings = false;
        for line in contents.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_settings = trimmed.eq_ignore_ascii_case("[Settings]");
                continue;
            }
            if !in_settings {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("gtk-font-name") {
                if let Some((key_tail, value)) = rest.split_once('=') {
                    if key_tail.trim().is_empty() && !value.trim().is_empty() {
                        return Some(value.trim().to_owned());
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn detect_kde_font_size_pt() -> Option<f32>
{
    let config_dir = xdg_config_home()?;
    let contents = std::fs::read_to_string(config_dir.join("kdeglobals")).ok()?;
    let mut in_general = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_general = trimmed.eq_ignore_ascii_case("[General]");
            continue;
        }
        if in_general {
            if let Some(rest) = trimmed.strip_prefix("font") {
                if let Some((key_tail, value)) = rest.split_once('=') {
                    if key_tail.trim().is_empty() {
                        return value.split(',').nth(1)?.trim().parse::<f32>().ok().filter(|v| (6.0..=28.0).contains(v));
                    }
                }
            }
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_pango_font_size_pt(raw: &str) -> Option<f32>
{
    let trimmed = raw.trim().trim_matches(|ch| ch == '\'' || ch == '"').trim();
    let last = trimmed.split_whitespace().last()?.trim_end_matches(',');
    let numeric = last.strip_suffix("pt").or_else(|| last.strip_suffix("PT")).unwrap_or(last);
    numeric.parse::<f32>().ok().filter(|v| (6.0..=28.0).contains(v))
}

#[cfg(target_os = "linux")]
fn detect_kde_font() -> Option<String>
{
    let config_dir = xdg_config_home()?;
    let contents = std::fs::read_to_string(config_dir.join("kdeglobals")).ok()?;
    let mut in_general = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_general = trimmed.eq_ignore_ascii_case("[General]");
            continue;
        }
        if in_general {
            if let Some(rest) = trimmed.strip_prefix("font") {
                if let Some((key_tail, value)) = rest.split_once('=') {
                    if key_tail.trim().is_empty() {
                        if let Some(family) = parse_kde_font_family(value) {
                            return Some(family);
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn fc_match_family(pattern: &str) -> Option<String>
{
    let out = std::process::Command::new("fc-match").args(["-f", "%{family[0]}\n", pattern]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let family = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_owned();
    if family.is_empty() {
        None
    } else {
        Some(family)
    }
}

#[cfg(any(target_os = "linux", test))]
fn is_pango_size_token(token: &str) -> bool
{
    let clean = token.trim_end_matches(',');
    let numeric = clean
        .strip_suffix("px")
        .or_else(|| clean.strip_suffix("pt"))
        .or_else(|| clean.strip_suffix("PX"))
        .or_else(|| clean.strip_suffix("PT"))
        .unwrap_or(clean);
    numeric.parse::<f32>().is_ok()
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_pango_font_family(raw: &str) -> Option<String>
{
    let trimmed = raw.trim().trim_matches(|ch| ch == '\'' || ch == '"').trim();
    if trimmed.is_empty() {
        return None;
    }
    let primary_part = trimmed.split(',').next().unwrap_or(trimmed).trim();
    if primary_part.is_empty() {
        return None;
    }
    let mut tokens: Vec<&str> = primary_part.split_whitespace().collect();
    if tokens.len() > 1 && tokens.last().is_some_and(|last| is_pango_size_token(last)) {
        tokens.pop();
    }
    while tokens.len() > 1 {
        if tokens.len() > 2 {
            let pair = (
                tokens[tokens.len() - 2].trim_end_matches(',').to_ascii_lowercase(),
                tokens[tokens.len() - 1].trim_end_matches(',').to_ascii_lowercase(),
            );
            let two_word_style = matches!(
                (pair.0.as_str(), pair.1.as_str()),
                ("semi" | "demi" | "extra" | "ultra", "bold" | "light" | "condensed" | "expanded" | "black")
            );
            if two_word_style {
                tokens.pop();
                tokens.pop();
                continue;
            }
        }
        let Some(last) = tokens.last() else {
            break;
        };
        let normalized = last.trim_end_matches(',').to_ascii_lowercase();
        let is_style = matches!(
            normalized.as_str(),
            "regular"
                | "normal"
                | "book"
                | "medium"
                | "light"
                | "thin"
                | "ultralight"
                | "extralight"
                | "semibold"
                | "semi-bold"
                | "demibold"
                | "bold"
                | "extrabold"
                | "ultra-bold"
                | "black"
                | "heavy"
                | "italic"
                | "oblique"
                | "condensed"
                | "expanded"
                | "semi-condensed"
        );
        if is_style {
            tokens.pop();
        } else {
            break;
        }
    }
    let family = tokens.join(" ").trim_end_matches(',').trim().to_owned();
    if family.is_empty() {
        None
    } else {
        Some(family)
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn parse_kde_font_family(raw: &str) -> Option<String>
{
    let family = raw.split(',').next()?.trim().trim_matches(|ch| ch == '\'' || ch == '"').trim();
    if family.is_empty() {
        None
    } else {
        Some(family.to_owned())
    }
}
