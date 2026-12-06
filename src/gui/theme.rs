use std::sync::OnceLock;
use std::time::Duration;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{div, hsla, linear_color_stop, linear_gradient, px, App, Background, BoxShadow, Div, Hsla, InteractiveElement, SharedString, Stateful, Styled};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemFontConfig
{
    pub primary: Option<String>,
    pub cjk_fallback: Option<String>,
}

pub fn system_font_config() -> &'static SystemFontConfig
{
    static CONFIG: OnceLock<SystemFontConfig> = OnceLock::new();
    CONFIG.get_or_init(detect_system_font_config)
}

#[cfg(target_os = "linux")]
fn detect_system_font_config() -> SystemFontConfig
{
    let primary = detect_gsettings_font()
        .or_else(detect_gtk_ini_font)
        .or_else(detect_kde_font)
        .or_else(|| fc_match_family("sans-serif"));
    let cjk_fallback = fc_match_family("sans-serif:lang=zh-cn").filter(|cjk| primary.as_deref() != Some(cjk.as_str()));
    SystemFontConfig { primary, cjk_fallback }
}

#[cfg(not(target_os = "linux"))]
fn detect_system_font_config() -> SystemFontConfig
{
    SystemFontConfig::default()
}

#[cfg(target_os = "linux")]
fn detect_gsettings_font() -> Option<String>
{
    let runner = crate::core::command::LocalCommandRunner;
    let spec = crate::core::command::CommandSpec::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "font-name"])
        .timeout(Duration::from_millis(1500));
    let output = crate::core::command::CommandRunner::run(&runner, &spec).ok()?;
    if !output.success() {
        return None;
    }
    parse_pango_font_family(&output.stdout)
}

#[cfg(target_os = "linux")]
fn xdg_config_home() -> Option<std::path::PathBuf>
{
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
}

#[cfg(target_os = "linux")]
fn detect_gtk_ini_font() -> Option<String>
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
                    if key_tail.trim().is_empty() {
                        if let Some(family) = parse_pango_font_family(value) {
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
    let runner = crate::core::command::LocalCommandRunner;
    let spec = crate::core::command::CommandSpec::new("fc-match")
        .args(["-f", "%{family[0]}\n", pattern])
        .timeout(Duration::from_millis(1500));
    let output = crate::core::command::CommandRunner::run(&runner, &spec).ok()?;
    if !output.success() {
        return None;
    }
    let family = output.stdout.lines().next()?.trim().to_owned();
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
fn parse_pango_font_family(raw: &str) -> Option<String>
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
fn parse_kde_font_family(raw: &str) -> Option<String>
{
    let family = raw.split(',').next()?.trim().trim_matches(|ch| ch == '\'' || ch == '"').trim();
    if family.is_empty() {
        None
    } else {
        Some(family.to_owned())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette
{
    pub light: bool,
    pub opaque: bool,
    pub background: Hsla,
    pub rail_bg: Hsla,
    pub rail_sheen_top: Hsla,
    pub rail_sheen_bottom: Hsla,
    pub panel: Hsla,
    pub content_top: Hsla,
    pub content_bottom: Hsla,
    pub pill_sheen_top: Hsla,
    pub pill_sheen_bottom: Hsla,
    pub panel_strong: Hsla,
    pub panel_hover: Hsla,
    pub inset_bg: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub divider: Hsla,
    pub specular_edge: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_secondary: Hsla,
    pub accent_text: Hsla,
    pub violet: Hsla,
    pub amber: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
}

impl Palette
{
    pub fn glass_rail_bg(self) -> Background
    {
        if self.opaque {
            self.rail_bg.into()
        } else {
            linear_gradient(168., linear_color_stop(self.rail_sheen_top, 0.), linear_color_stop(self.rail_sheen_bottom, 1.))
        }
    }

    pub fn content_surface(self) -> Background
    {
        if self.opaque {
            self.panel_strong.into()
        } else {
            linear_gradient(180., linear_color_stop(self.content_top, 0.), linear_color_stop(self.content_bottom, 1.))
        }
    }

    pub fn glass_pill_bg(self) -> Background
    {
        if self.opaque {
            self.panel.into()
        } else {
            linear_gradient(155., linear_color_stop(self.pill_sheen_top, 0.), linear_color_stop(self.pill_sheen_bottom, 1.))
        }
    }

    pub fn glass_elevated(self) -> Background
    {
        if self.opaque {
            self.panel_strong.into()
        } else {
            linear_gradient(155., linear_color_stop(self.panel_strong, 0.), linear_color_stop(self.panel, 1.))
        }
    }

    pub fn primary_button_bg(self) -> Background
    {
        if self.opaque {
            self.accent.into()
        } else {
            linear_gradient(135., linear_color_stop(self.accent, 0.), linear_color_stop(self.accent_secondary, 1.))
        }
    }
}

pub fn palette(light: bool, reduce_transparency: bool) -> Palette
{
    palette_for_platform(light, reduce_transparency, cfg!(target_os = "windows"))
}

pub(crate) fn palette_for_platform(light: bool, reduce_transparency: bool, is_windows: bool) -> Palette
{
    let mut p = match (light, reduce_transparency) {
        (true, true) => Palette {
            light: true,
            opaque: true,
            background: hsla(214. / 360., 0.34, 0.965, 1.),
            rail_bg: hsla(0., 0., 1., 1.),
            rail_sheen_top: hsla(0., 0., 1., 1.),
            rail_sheen_bottom: hsla(0., 0., 1., 1.),
            panel: hsla(0., 0., 1., 1.),
            content_top: hsla(0., 0., 1., 1.),
            content_bottom: hsla(210. / 360., 0.40, 0.985, 1.),
            pill_sheen_top: hsla(0., 0., 1., 1.),
            pill_sheen_bottom: hsla(210. / 360., 0.40, 0.98, 1.),
            panel_strong: hsla(0., 0., 1., 1.),
            panel_hover: hsla(214. / 360., 0.35, 0.95, 1.),
            inset_bg: hsla(214. / 360., 0.32, 0.94, 1.),
            border: hsla(214. / 360., 0.28, 0.84, 1.),
            border_strong: hsla(214. / 360., 0.25, 0.72, 1.),
            divider: hsla(214. / 360., 0.26, 0.86, 1.),
            specular_edge: hsla(0., 0., 1., 0.80),
            text: hsla(222. / 360., 0.42, 0.12, 1.),
            muted: hsla(215. / 360., 0.18, 0.42, 1.),
            accent: hsla(211. / 360., 1.0, 0.50, 1.),
            accent_secondary: hsla(217. / 360., 0.94, 0.56, 1.),
            accent_text: hsla(0., 0., 1., 1.),
            violet: hsla(258. / 360., 0.72, 0.54, 1.),
            amber: hsla(28. / 360., 0.90, 0.44, 1.),
            success: hsla(158. / 360., 0.82, 0.32, 1.),
            warning: hsla(36. / 360., 0.92, 0.42, 1.),
            danger: hsla(0. / 360., 0.78, 0.52, 1.),
        },
        (true, false) => Palette {
            light: true,
            opaque: false,
            background: hsla(216. / 360., 0.32, 0.985, 0.78),
            rail_bg: hsla(0., 0., 1., 0.78),
            rail_sheen_top: hsla(0., 0., 1., 0.88),
            rail_sheen_bottom: hsla(212. / 360., 0.42, 0.98, 0.68),
            panel: hsla(214. / 360., 0.35, 0.98, 0.76),
            content_top: hsla(0., 0., 1., 0.92),
            content_bottom: hsla(214. / 360., 0.28, 0.99, 0.86),
            pill_sheen_top: hsla(0., 0., 1., 0.92),
            pill_sheen_bottom: hsla(214. / 360., 0.38, 0.97, 0.74),
            panel_strong: hsla(0., 0., 1., 0.94),
            panel_hover: hsla(214. / 360., 0.32, 0.95, 0.88),
            inset_bg: hsla(216. / 360., 0.32, 0.95, 0.78),
            border: hsla(0., 0., 1., 0.95),
            border_strong: hsla(0., 0., 1., 1.0),
            divider: hsla(215. / 360., 0.22, 0.16, 0.09),
            specular_edge: hsla(0., 0., 1., 1.0),
            text: hsla(222. / 360., 0.42, 0.12, 1.),
            muted: hsla(215. / 360., 0.18, 0.42, 1.),
            accent: hsla(211. / 360., 1.0, 0.50, 1.),
            accent_secondary: hsla(217. / 360., 0.94, 0.56, 1.),
            accent_text: hsla(0., 0., 1., 1.),
            violet: hsla(258. / 360., 0.72, 0.54, 1.),
            amber: hsla(28. / 360., 0.90, 0.44, 1.),
            success: hsla(158. / 360., 0.82, 0.32, 1.),
            warning: hsla(36. / 360., 0.92, 0.42, 1.),
            danger: hsla(0. / 360., 0.78, 0.52, 1.),
        },
        (false, true) => Palette {
            light: false,
            opaque: true,
            background: hsla(220. / 360., 0.26, 0.09, 1.),
            rail_bg: hsla(220. / 360., 0.24, 0.12, 1.),
            rail_sheen_top: hsla(220. / 360., 0.24, 0.12, 1.),
            rail_sheen_bottom: hsla(220. / 360., 0.24, 0.12, 1.),
            panel: hsla(220. / 360., 0.24, 0.14, 1.),
            content_top: hsla(220. / 360., 0.24, 0.15, 1.),
            content_bottom: hsla(220. / 360., 0.24, 0.13, 1.),
            pill_sheen_top: hsla(220. / 360., 0.24, 0.16, 1.),
            pill_sheen_bottom: hsla(220. / 360., 0.24, 0.13, 1.),
            panel_strong: hsla(220. / 360., 0.24, 0.17, 1.),
            panel_hover: hsla(220. / 360., 0.24, 0.22, 1.),
            inset_bg: hsla(222. / 360., 0.26, 0.10, 1.),
            border: hsla(218. / 360., 0.25, 0.25, 1.),
            border_strong: hsla(218. / 360., 0.25, 0.36, 1.),
            divider: hsla(218. / 360., 0.25, 0.25, 1.),
            specular_edge: hsla(0., 0., 1., 0.08),
            text: hsla(214. / 360., 0.35, 0.96, 1.),
            muted: hsla(216. / 360., 0.18, 0.66, 1.),
            accent: hsla(210. / 360., 1.0, 0.52, 1.),
            accent_secondary: hsla(202. / 360., 0.96, 0.58, 1.),
            accent_text: hsla(0., 0., 1., 1.),
            violet: hsla(258. / 360., 0.76, 0.72, 1.),
            amber: hsla(32. / 360., 0.92, 0.62, 1.),
            success: hsla(158. / 360., 0.64, 0.52, 1.),
            warning: hsla(43. / 360., 0.96, 0.56, 1.),
            danger: hsla(0. / 360., 0.91, 0.71, 1.),
        },
        (false, false) => Palette {
            light: false,
            opaque: false,
            background: hsla(224. / 360., 0.24, 0.085, 0.68),
            rail_bg: hsla(222. / 360., 0.24, 0.16, 0.54),
            rail_sheen_top: hsla(220. / 360., 0.22, 0.22, 0.60),
            rail_sheen_bottom: hsla(224. / 360., 0.26, 0.12, 0.46),
            panel: hsla(222. / 360., 0.24, 0.16, 0.52),
            content_top: hsla(223. / 360., 0.22, 0.14, 0.76),
            content_bottom: hsla(224. / 360., 0.24, 0.115, 0.70),
            pill_sheen_top: hsla(0., 0., 1., 0.15),
            pill_sheen_bottom: hsla(0., 0., 1., 0.05),
            panel_strong: hsla(218. / 360., 0.22, 0.26, 0.72),
            panel_hover: hsla(0., 0., 1., 0.13),
            inset_bg: hsla(224. / 360., 0.26, 0.075, 0.68),
            border: hsla(0., 0., 1., 0.18),
            border_strong: hsla(0., 0., 1., 0.30),
            divider: hsla(0., 0., 1., 0.09),
            specular_edge: hsla(0., 0., 1., 0.42),
            text: hsla(214. / 360., 0.35, 0.96, 1.),
            muted: hsla(216. / 360., 0.18, 0.66, 1.),
            accent: hsla(210. / 360., 1.0, 0.52, 1.),
            accent_secondary: hsla(202. / 360., 0.96, 0.58, 1.),
            accent_text: hsla(0., 0., 1., 1.),
            violet: hsla(258. / 360., 0.84, 0.76, 1.),
            amber: hsla(32. / 360., 0.94, 0.66, 1.),
            success: hsla(158. / 360., 0.64, 0.52, 1.),
            warning: hsla(43. / 360., 0.96, 0.56, 1.),
            danger: hsla(0. / 360., 0.91, 0.71, 1.),
        },
    };
    if is_windows && !reduce_transparency {
        p.background = if light {
            hsla(215. / 360., 0.30, 0.96, 0.94)
        } else {
            hsla(222. / 360., 0.25, 0.105, 0.92)
        };
    }
    p
}

pub fn liquid_glass_shadows(p: Palette, elevated: bool) -> Vec<BoxShadow>
{
    if p.opaque {
        return vec![BoxShadow::new(px(0.), px(1.), p.specular_edge).blur_radius(px(0.)).inset()];
    }
    if p.light {
        let outer_ring = if elevated { 0.22 } else { 0.18 };
        let ambient = if elevated { 0.11 } else { 0.08 };
        let drop_blur = if elevated { 26. } else { 20. };
        let offset_y = if elevated { 12. } else { 8. };
        vec![
            BoxShadow::new(px(0.), px(1.5), p.specular_edge).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(1.), px(0.), hsla(0., 0., 1., 0.86)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(-1.), hsla(206. / 360., 0.90, 0.66, 0.18)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(-1.), px(0.), hsla(235. / 360., 0.80, 0.74, 0.10)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(0.), hsla(215. / 360., 0.22, 0.42, outer_ring))
                .blur_radius(px(0.))
                .spread_radius(px(1.)),
            BoxShadow::new(px(0.), px(2.), hsla(222. / 360., 0.47, 0.11, 0.05)).blur_radius(px(5.)),
            BoxShadow::new(px(0.), px(offset_y), hsla(222. / 360., 0.47, 0.11, ambient))
                .blur_radius(px(drop_blur))
                .spread_radius(px(-6.)),
        ]
    } else {
        let top_alpha = if elevated { 0.46 } else { 0.38 };
        let left_alpha = if elevated { 0.24 } else { 0.18 };
        let ambient = if elevated { 0.42 } else { 0.32 };
        let drop_blur = if elevated { 26. } else { 20. };
        let offset_y = if elevated { 12. } else { 8. };
        vec![
            BoxShadow::new(px(0.), px(1.), hsla(0., 0., 1., top_alpha)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(1.), px(0.), hsla(0., 0., 1., left_alpha)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(-1.), hsla(202. / 360., 0.94, 0.66, 0.18)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(-1.), px(0.), hsla(240. / 360., 0.80, 0.72, 0.10)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(0.), hsla(224. / 360., 0.60, 0.02, 0.48))
                .blur_radius(px(0.))
                .spread_radius(px(1.)),
            BoxShadow::new(px(0.), px(2.), hsla(224. / 360., 0.55, 0.02, 0.22)).blur_radius(px(6.)),
            BoxShadow::new(px(0.), px(offset_y), hsla(224. / 360., 0.55, 0.02, ambient))
                .blur_radius(px(drop_blur))
                .spread_radius(px(-6.)),
        ]
    }
}

pub fn content_card_shadows(p: Palette) -> Vec<BoxShadow>
{
    if p.opaque {
        return vec![BoxShadow::new(px(0.), px(1.), p.specular_edge).blur_radius(px(0.)).inset()];
    }
    if p.light {
        vec![
            BoxShadow::new(px(0.), px(1.), hsla(0., 0., 1., 0.70)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(3.), hsla(222. / 360., 0.47, 0.11, 0.05))
                .blur_radius(px(10.))
                .spread_radius(px(-2.)),
        ]
    } else {
        vec![
            BoxShadow::new(px(0.), px(1.), hsla(0., 0., 1., 0.09)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(4.), hsla(224. / 360., 0.55, 0.02, 0.24))
                .blur_radius(px(12.))
                .spread_radius(px(-3.)),
        ]
    }
}

pub fn glass_rail(element: Div, p: Palette) -> Div
{
    element
        .rounded(px(22.))
        .border_1()
        .border_color(p.border)
        .bg(p.glass_rail_bg())
        .shadow(liquid_glass_shadows(p, false))
}

pub fn glass_card(element: Div, p: Palette) -> Div
{
    element
        .rounded(px(16.))
        .border_1()
        .border_color(p.divider)
        .bg(p.content_surface())
        .shadow(content_card_shadows(p))
}

pub fn glass_toolbar_capsule(element: Div, p: Palette) -> Div
{
    element
        .rounded_full()
        .border_1()
        .border_color(p.border_strong)
        .bg(p.glass_elevated())
        .shadow(liquid_glass_shadows(p, false))
}

pub fn glass_card_elevated(element: Div, p: Palette) -> Div
{
    element
        .rounded(px(18.))
        .border_1()
        .border_color(p.border_strong)
        .bg(p.glass_elevated())
        .shadow(liquid_glass_shadows(p, true))
}

pub fn glass_inset_panel(element: Div, p: Palette) -> Div
{
    let mut shadows = Vec::new();
    if !p.opaque {
        if p.light {
            shadows.push(BoxShadow::new(px(0.), px(1.), hsla(218. / 360., 0.35, 0.18, 0.07)).blur_radius(px(2.)).inset());
            shadows.push(BoxShadow::new(px(0.), px(1.), hsla(0., 0., 1., 0.85)).blur_radius(px(0.)));
        } else {
            shadows.push(BoxShadow::new(px(0.), px(1.), hsla(224. / 360., 0.5, 0.02, 0.38)).blur_radius(px(2.)).inset());
        }
    }
    element.rounded(px(12.)).border_1().border_color(p.divider).bg(p.inset_bg).shadow(shadows)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillVariant
{
    Primary,
    Glass,
    Ghost,
    Danger,
    Warning,
}

pub fn glass_pill_button(id: impl Into<SharedString>, p: Palette, variant: PillVariant, active: bool) -> Stateful<Div>
{
    let glass_shadow = if p.opaque {
        vec![]
    } else if p.light {
        vec![
            BoxShadow::new(px(0.), px(1.), p.specular_edge).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(0.), hsla(215. / 360., 0.25, 0.42, 0.20))
                .blur_radius(px(0.))
                .spread_radius(px(1.)),
            BoxShadow::new(px(0.), px(2.), hsla(222. / 360., 0.47, 0.11, 0.07))
                .blur_radius(px(6.))
                .spread_radius(px(-1.)),
        ]
    } else {
        vec![
            BoxShadow::new(px(0.), px(1.), p.specular_edge).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(2.), hsla(224. / 360., 0.55, 0.02, 0.24)).blur_radius(px(6.)),
        ]
    };

    let active_thumb_shadow = if p.opaque {
        vec![]
    } else if p.light {
        vec![
            BoxShadow::new(px(0.), px(1.), p.specular_edge).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(1.), hsla(222. / 360., 0.47, 0.11, 0.08)).blur_radius(px(3.)),
        ]
    } else {
        vec![
            BoxShadow::new(px(0.), px(1.), hsla(0., 0., 1., 0.26)).blur_radius(px(0.)).inset(),
            BoxShadow::new(px(0.), px(1.), hsla(224. / 360., 0.55, 0.02, 0.28)).blur_radius(px(4.)),
        ]
    };

    let (bg, border, text_color, shadow) = match variant {
        PillVariant::Primary => (
            p.primary_button_bg(),
            p.accent,
            p.accent_text,
            if p.opaque {
                vec![]
            } else {
                vec![
                    BoxShadow::new(px(0.), px(1.), hsla(210. / 360., 0.9, 0.92, 0.42)).blur_radius(px(0.)).inset(),
                    BoxShadow::new(px(0.), px(4.), hsla(211. / 360., 1.0, 0.50, 0.24))
                        .blur_radius(px(8.))
                        .spread_radius(px(-2.)),
                ]
            },
        ),
        PillVariant::Glass if active => (p.panel_strong.into(), p.accent, p.text, glass_shadow),
        PillVariant::Glass => (p.glass_pill_bg(), p.border, p.text, glass_shadow),
        PillVariant::Ghost if active => (
            if p.light { p.panel_strong } else { hsla(0., 0., 1., 0.14) }.into(),
            if p.light { p.divider } else { hsla(0., 0., 1., 0.20) },
            p.text,
            active_thumb_shadow,
        ),
        PillVariant::Ghost => (hsla(0., 0., 0., 0.).into(), hsla(0., 0., 0., 0.), p.muted, vec![]),
        PillVariant::Danger => (
            hsla(p.danger.h, p.danger.s, p.danger.l, if p.opaque { 0.22 } else { 0.16 }).into(),
            hsla(p.danger.h, p.danger.s, p.danger.l, 0.55),
            p.danger,
            vec![],
        ),
        PillVariant::Warning => (
            hsla(p.warning.h, p.warning.s, p.warning.l, if p.opaque { 0.22 } else { 0.16 }).into(),
            hsla(p.warning.h, p.warning.s, p.warning.l, 0.55),
            p.warning,
            vec![],
        ),
    };

    div()
        .id(id.into())
        .tab_index(0)
        .px_3()
        .py_1()
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(text_color)
        .shadow(shadow)
        .text_xs()
        .flex()
        .items_center()
        .gap_1p5()
        .cursor_pointer()
        .hover(move |style| match variant {
            PillVariant::Primary => style.opacity(0.90),
            _ => style
                .bg(p.panel_hover)
                .border_color(if p.light && !p.opaque { p.divider } else { p.border_strong })
                .text_color(p.text),
        })
}

pub fn apply_gpui_theme(p: Palette, reduce_motion: bool, cx: &mut App)
{
    let target_mode = if p.light { ThemeMode::Light } else { ThemeMode::Dark };
    if Theme::global(cx).mode != target_mode {
        Theme::change(target_mode, None, cx);
    }

    let widget_border = if p.light && !p.opaque { hsla(215. / 360., 0.25, 0.45, 0.26) } else { p.border };
    let window_border = if p.light && !p.opaque { hsla(215. / 360., 0.25, 0.45, 0.28) } else { p.border_strong };

    Theme::update(cx, |theme| {
        if let Some(primary) = &system_font_config().primary {
            theme.font_family = SharedString::from(primary.clone());
        }
        theme.radius = px(10.);
        theme.radius_lg = px(16.);
        theme.focus_ring = true;

        theme.colors.background = p.background;
        theme.tokens.background = p.background.into();
        theme.colors.window_border = window_border;
        theme.colors.foreground = p.text;
        theme.colors.muted = p.panel;
        theme.colors.muted_foreground = p.muted;
        theme.colors.border = widget_border;
        theme.colors.input = p.inset_bg;
        theme.colors.ring = p.accent;
        theme.colors.caret = p.accent;
        theme.colors.selection = hsla(p.accent.h, p.accent.s, p.accent.l, 0.28);

        theme.colors.primary = p.accent;
        theme.colors.primary_foreground = p.accent_text;
        theme.colors.primary_hover = p.accent_secondary;
        theme.colors.primary_active = p.accent_secondary;

        theme.colors.secondary = p.panel;
        theme.colors.secondary_foreground = p.text;
        theme.colors.secondary_hover = p.panel_hover;
        theme.colors.secondary_active = p.panel_strong;

        theme.colors.accent = p.panel_hover;
        theme.colors.accent_foreground = p.text;

        theme.colors.switch = if p.light {
            hsla(215. / 360., 0.25, 0.76, 0.85)
        } else if p.opaque {
            p.panel_hover
        } else {
            hsla(220. / 360., 0.25, 0.28, 0.65)
        };
        theme.colors.switch_thumb = if p.light { hsla(0., 0., 1., 1.) } else { p.text };

        theme.colors.title_bar = hsla(0., 0., 0., 0.);
        theme.colors.title_bar_border = hsla(0., 0., 0., 0.);

        theme.colors.scrollbar = hsla(0., 0., 0., 0.);
        theme.colors.scrollbar_thumb = if p.light {
            hsla(215. / 360., 0.25, 0.30, if p.opaque { 0.32 } else { 0.22 })
        } else {
            hsla(210. / 360., 0.30, 0.85, if p.opaque { 0.35 } else { 0.22 })
        };
        theme.colors.scrollbar_thumb_hover = if p.light {
            hsla(215. / 360., 0.25, 0.25, if p.opaque { 0.48 } else { 0.38 })
        } else {
            hsla(210. / 360., 0.40, 0.90, if p.opaque { 0.55 } else { 0.40 })
        };

        if reduce_motion {
            theme.motion.duration_fast = Duration::ZERO;
            theme.motion.duration_normal = Duration::ZERO;
            theme.motion.duration_slow = Duration::ZERO;
        } else {
            theme.motion.duration_fast = Duration::from_millis(120);
            theme.motion.duration_normal = Duration::from_millis(180);
            theme.motion.duration_slow = Duration::from_millis(260);
        }
    });
}

#[cfg(test)]
mod tests
{
    use super::{parse_kde_font_family, parse_pango_font_family};

    #[test]
    fn parses_pango_font_strings()
    {
        assert_eq!(parse_pango_font_family("'PingFang SC 11'"), Some("PingFang SC".to_owned()));
        assert_eq!(parse_pango_font_family("Noto Sans CJK SC Regular 10.5"), Some("Noto Sans CJK SC".to_owned()));
        assert_eq!(parse_pango_font_family("Inter Semi-Bold 11"), Some("Inter".to_owned()));
        assert_eq!(parse_pango_font_family("Inter, 11"), Some("Inter".to_owned()));
        assert_eq!(parse_pango_font_family("Inter 14px"), Some("Inter".to_owned()));
        assert_eq!(parse_pango_font_family("Inter, Noto Sans 11"), Some("Inter".to_owned()));
        assert_eq!(parse_pango_font_family("IBM Plex Sans Semi Bold 10"), Some("IBM Plex Sans".to_owned()));
        assert_eq!(parse_pango_font_family("  '' "), None);
    }

    #[test]
    fn parses_kde_font_strings()
    {
        assert_eq!(parse_kde_font_family("PingFang SC,11,-1,5,50,0,0,0,0,0"), Some("PingFang SC".to_owned()));
        assert_eq!(parse_kde_font_family("Noto Sans"), Some("Noto Sans".to_owned()));
        assert_eq!(parse_kde_font_family(""), None);
    }

    #[test]
    fn windows_translucent_background_is_cohesive()
    {
        use super::palette_for_platform;

        assert!(palette_for_platform(true, false, true).background.a >= 0.92);
        assert!(palette_for_platform(false, false, true).background.a >= 0.90);
        assert_eq!(palette_for_platform(true, true, true).background.a, 1.0);
        assert_eq!(palette_for_platform(false, true, true).background.a, 1.0);
        assert!((palette_for_platform(true, false, false).background.a - 0.78).abs() < 1e-6);
        assert!((palette_for_platform(false, false, false).background.a - 0.68).abs() < 1e-6);
    }
}
