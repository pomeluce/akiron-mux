//! Syntax highlighting palettes and cached `gpui-kit` `HighlightTheme` definitions for fenced code blocks.

use std::sync::{Arc, LazyLock};

use gpui_kit::component::highlighter::{FontStyle, FontWeightContent, HighlightTheme, ThemeStyle};
use gpui_kit::{rgb, Hsla};

use crate::preferences::CodeBlockTheme;

/// Resolved syntax highlighting & surface colors for a fenced code block (`#3`).
#[derive(Clone)]
pub struct CodeBlockSurface
{
    pub highlight_theme: Arc<HighlightTheme>,
    pub bg: u32,
    pub fg: u32,
    pub border: u32,
    pub badge_bg: u32,
    pub muted_fg: u32,
    pub is_dark: bool,
}

#[derive(Clone, Copy)]
struct CodePaletteSpec
{
    name: &'static str,
    is_dark: bool,
    bg: u32,
    fg: u32,
    border: u32,
    badge_bg: u32,
    comment: u32,
    keyword: u32,
    string: u32,
    number: u32,
    function: u32,
    type_color: u32,
    attribute: u32,
    operator: u32,
    punctuation: u32,
    link: u32,
}

fn build_highlight_theme(spec: CodePaletteSpec) -> Arc<HighlightTheme>
{
    let mut t = if spec.is_dark {
        (*HighlightTheme::default_dark()).clone()
    } else {
        (*HighlightTheme::default_light()).clone()
    };
    t.name = spec.name.into();
    t.style.editor_background = Some(Hsla::from(rgb(spec.bg)));
    t.style.editor_foreground = Some(Hsla::from(rgb(spec.fg)));
    t.style.editor_gutter_background = Some(Hsla::from(rgb(spec.bg)));
    t.style.editor_active_line = Some(if spec.is_dark {
        gpui_kit::hsla(0., 0., 1., 0.04)
    } else {
        gpui_kit::hsla(0., 0., 0., 0.035)
    });

    let mk = |hex: u32, italic: bool, bold: bool| -> Option<ThemeStyle> {
        let mut ts: ThemeStyle = serde_json::from_str("{}").unwrap();
        ts.color = Some(Hsla::from(rgb(hex)));
        if italic {
            ts.font_style = Some(FontStyle::Italic);
        }
        if bold {
            ts.font_weight = Some(FontWeightContent::Semibold);
        }
        Some(ts)
    };

    let s = &mut t.style.syntax;
    s.comment = mk(spec.comment, true, false);
    s.comment_doc = mk(spec.comment, true, false);
    s.keyword = mk(spec.keyword, false, false);
    s.preproc = mk(spec.keyword, false, false);
    s.string = mk(spec.string, false, false);
    s.string_escape = mk(spec.number, false, false);
    s.string_regex = mk(spec.string, false, false);
    s.string_special = mk(spec.string, false, false);
    s.string_special_symbol = mk(spec.number, false, false);
    s.number = mk(spec.number, false, false);
    s.boolean = mk(spec.number, false, false);
    s.constant = mk(spec.number, false, false);
    s.function = mk(spec.function, false, false);
    s.constructor = mk(spec.type_color, false, false);
    s.type_ = mk(spec.type_color, false, false);
    s.enum_ = mk(spec.type_color, false, false);
    s.variant = mk(spec.type_color, false, false);
    s.tag = mk(spec.function, false, false);
    s.tag_doctype = mk(spec.comment, false, false);
    s.attribute = mk(spec.attribute, false, false);
    s.property = mk(spec.attribute, false, false);
    s.label = mk(spec.type_color, false, false);
    s.variable = mk(spec.fg, false, false);
    s.variable_special = mk(spec.number, false, false);
    s.primary = mk(spec.fg, false, false);
    s.embedded = mk(spec.fg, false, false);
    s.operator = mk(spec.operator, false, false);
    s.punctuation = mk(spec.punctuation, false, false);
    s.punctuation_bracket = mk(spec.punctuation, false, false);
    s.punctuation_delimiter = mk(spec.punctuation, false, false);
    s.punctuation_list_marker = mk(spec.keyword, false, false);
    s.punctuation_special = mk(spec.number, false, false);
    s.text_literal = mk(spec.string, false, false);
    s.title = mk(spec.function, false, true);
    s.emphasis = mk(spec.fg, true, false);
    s.emphasis_strong = mk(spec.fg, false, true);
    s.link_text = mk(spec.link, false, false);
    s.link_uri = mk(spec.link, false, false);
    Arc::new(t)
}

/// Resolves the configured `CodeBlockTheme` into a cached static `Arc<HighlightTheme>` and matching
/// surface tokens (`bg`, `fg`, `border`, `badge_bg`) so `gpui-kit`'s highlighter cache hits every frame (`#3`, `#13`).
pub fn resolve_code_block_theme(theme: CodeBlockTheme, app_is_dark: bool) -> CodeBlockSurface
{
    // Exact ChatGPT / Codex default dark hljs palette (`#13`):
    // deep matte #0D0D0D surface, vivid blue keywords (#2E95D3), emerald strings (#00A67D),
    // coral functions/tags (#F22C3D), amber types (#E9950C), magenta numbers/attrs (#DF3079).
    const SPEC_CHATGPT_DARK: CodePaletteSpec = CodePaletteSpec {
        name: "ChatGPT Dark",
        is_dark: true,
        bg: 0x0D0D0D,
        fg: 0xECECEC,
        border: 0x2A2A2A,
        badge_bg: 0x1A1A1A,
        comment: 0x8E8EA0,
        keyword: 0x2E95D3,
        string: 0x00A67D,
        number: 0xDF3079,
        function: 0xF22C3D,
        type_color: 0xE9950C,
        attribute: 0xDF3079,
        operator: 0xD1D5DB,
        punctuation: 0x9CA3AF,
        link: 0x2E95D3,
    };
    const SPEC_CHATGPT_LIGHT: CodePaletteSpec = CodePaletteSpec {
        name: "ChatGPT Light",
        is_dark: false,
        bg: 0xF9F9F9,
        fg: 0x1F2328,
        border: 0xE5E5E5,
        badge_bg: 0xEFEFEF,
        comment: 0x6E7781,
        keyword: 0x0070C1,
        string: 0x008A65,
        number: 0xC41A68,
        function: 0xCF222E,
        type_color: 0xB54708,
        attribute: 0x8250DF,
        operator: 0x374151,
        punctuation: 0x6B7280,
        link: 0x0070C1,
    };
    const SPEC_ONE_DARK: CodePaletteSpec = CodePaletteSpec {
        name: "One Dark Pro",
        is_dark: true,
        bg: 0x282C34,
        fg: 0xABB2BF,
        border: 0x3A3F4B,
        badge_bg: 0x323842,
        comment: 0x7F848E,
        keyword: 0xC678DD,
        string: 0x98C379,
        number: 0xD19A66,
        function: 0x61AFEF,
        type_color: 0xE5C07B,
        attribute: 0xE06C75,
        operator: 0x56B6C2,
        punctuation: 0xABB2BF,
        link: 0x61AFEF,
    };
    const SPEC_GITHUB_DARK: CodePaletteSpec = CodePaletteSpec {
        name: "GitHub Dark",
        is_dark: true,
        bg: 0x0D1117,
        fg: 0xE6EDF3,
        border: 0x30363D,
        badge_bg: 0x161B22,
        comment: 0x8B949E,
        keyword: 0xFF7B72,
        string: 0xA5D6FF,
        number: 0x79C0FF,
        function: 0xD2A8FF,
        type_color: 0xFFA657,
        attribute: 0x7EE787,
        operator: 0xFF7B72,
        punctuation: 0xC9D1D9,
        link: 0x58A6FF,
    };
    const SPEC_GITHUB_LIGHT: CodePaletteSpec = CodePaletteSpec {
        name: "GitHub Light",
        is_dark: false,
        bg: 0xF6F8FA,
        fg: 0x24292F,
        border: 0xD0D7DE,
        badge_bg: 0xEAEEF2,
        comment: 0x6E7781,
        keyword: 0xCF222E,
        string: 0x0A3069,
        number: 0x0550AE,
        function: 0x8250DF,
        type_color: 0x953800,
        attribute: 0x116329,
        operator: 0xCF222E,
        punctuation: 0x57606A,
        link: 0x0969DA,
    };
    const SPEC_CATPPUCCIN_MOCHA: CodePaletteSpec = CodePaletteSpec {
        name: "Catppuccin Mocha",
        is_dark: true,
        bg: 0x1E1E2E,
        fg: 0xCDD6F4,
        border: 0x313244,
        badge_bg: 0x28283C,
        comment: 0x7F849C,
        keyword: 0xCBA6F7,
        string: 0xA6E3A1,
        number: 0xFAB387,
        function: 0x89B4FA,
        type_color: 0xF9E2AF,
        attribute: 0x94E2D5,
        operator: 0x89DCEB,
        punctuation: 0xBAC2DE,
        link: 0x89B4FA,
    };
    const SPEC_CATPPUCCIN_LATTE: CodePaletteSpec = CodePaletteSpec {
        name: "Catppuccin Latte",
        is_dark: false,
        bg: 0xEFF1F5,
        fg: 0x4C4F69,
        border: 0xCCD0DA,
        badge_bg: 0xE6E9EF,
        comment: 0x7C7F93,
        keyword: 0x8839EF,
        string: 0x40A02B,
        number: 0xFE640B,
        function: 0x1E66F5,
        type_color: 0xDF8E1D,
        attribute: 0x179299,
        operator: 0x04A5E5,
        punctuation: 0x6C6F85,
        link: 0x1E66F5,
    };
    const SPEC_TOKYO_NIGHT: CodePaletteSpec = CodePaletteSpec {
        name: "Tokyo Night",
        is_dark: true,
        bg: 0x1A1B26,
        fg: 0xC0CAF5,
        border: 0x2F3549,
        badge_bg: 0x24283B,
        comment: 0x565F89,
        keyword: 0xBB9AF7,
        string: 0x9ECE6A,
        number: 0xFF9E64,
        function: 0x7AA2F7,
        type_color: 0x2AC3DE,
        attribute: 0x73DACA,
        operator: 0x89DDFF,
        punctuation: 0xA9B1D6,
        link: 0x7AA2F7,
    };
    const SPEC_NORD: CodePaletteSpec = CodePaletteSpec {
        name: "Nord",
        is_dark: true,
        bg: 0x2E3440,
        fg: 0xD8DEE9,
        border: 0x434C5E,
        badge_bg: 0x3B4252,
        comment: 0x7B88A1,
        keyword: 0x81A1C1,
        string: 0xA3BE8C,
        number: 0xB48EAD,
        function: 0x88C0D0,
        type_color: 0x8FBCBB,
        attribute: 0xEBCB8B,
        operator: 0x81A1C1,
        punctuation: 0xECEFF4,
        link: 0x88C0D0,
    };
    const SPEC_DRACULA: CodePaletteSpec = CodePaletteSpec {
        name: "Dracula",
        is_dark: true,
        bg: 0x282A36,
        fg: 0xF8F8F2,
        border: 0x44475A,
        badge_bg: 0x343746,
        comment: 0x6272A4,
        keyword: 0xFF79C6,
        string: 0xF1FA8C,
        number: 0xBD93F9,
        function: 0x50FA7B,
        type_color: 0x8BE9FD,
        attribute: 0xFFB86C,
        operator: 0xFF79C6,
        punctuation: 0xF8F8F2,
        link: 0x8BE9FD,
    };
    const SPEC_SOLARIZED_DARK: CodePaletteSpec = CodePaletteSpec {
        name: "Solarized Dark",
        is_dark: true,
        bg: 0x002B36,
        fg: 0x93A1A1,
        border: 0x073642,
        badge_bg: 0x073642,
        comment: 0x586E75,
        keyword: 0x859900,
        string: 0x2AA198,
        number: 0xD33682,
        function: 0x268BD2,
        type_color: 0xB58900,
        attribute: 0xCB4B16,
        operator: 0x839496,
        punctuation: 0x657B83,
        link: 0x268BD2,
    };
    const SPEC_SOLARIZED_LIGHT: CodePaletteSpec = CodePaletteSpec {
        name: "Solarized Light",
        is_dark: false,
        bg: 0xFDF6E3,
        fg: 0x586E75,
        border: 0xE5DEC9,
        badge_bg: 0xEEE8D5,
        comment: 0x93A1A1,
        keyword: 0x859900,
        string: 0x2AA198,
        number: 0xD33682,
        function: 0x268BD2,
        type_color: 0xB58900,
        attribute: 0xCB4B16,
        operator: 0x657B83,
        punctuation: 0x839496,
        link: 0x268BD2,
    };

    static T_CHATGPT_DARK: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_CHATGPT_DARK));
    static T_CHATGPT_LIGHT: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_CHATGPT_LIGHT));
    static T_ONE_DARK: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_ONE_DARK));
    static T_GH_DARK: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_GITHUB_DARK));
    static T_GH_LIGHT: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_GITHUB_LIGHT));
    static T_CAT_MOCHA: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_CATPPUCCIN_MOCHA));
    static T_CAT_LATTE: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_CATPPUCCIN_LATTE));
    static T_TOKYO: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_TOKYO_NIGHT));
    static T_NORD: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_NORD));
    static T_DRACULA: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_DRACULA));
    static T_SOL_DARK: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_SOLARIZED_DARK));
    static T_SOL_LIGHT: LazyLock<Arc<HighlightTheme>> = LazyLock::new(|| build_highlight_theme(SPEC_SOLARIZED_LIGHT));

    let (spec, hl): (CodePaletteSpec, Arc<HighlightTheme>) = match (theme, app_is_dark) {
        (CodeBlockTheme::Auto, true) => (SPEC_CHATGPT_DARK, T_CHATGPT_DARK.clone()),
        (CodeBlockTheme::Auto, false) => (SPEC_CHATGPT_LIGHT, T_CHATGPT_LIGHT.clone()),
        (CodeBlockTheme::OneDark, _) => (SPEC_ONE_DARK, T_ONE_DARK.clone()),
        (CodeBlockTheme::GitHub, true) => (SPEC_GITHUB_DARK, T_GH_DARK.clone()),
        (CodeBlockTheme::GitHub, false) => (SPEC_GITHUB_LIGHT, T_GH_LIGHT.clone()),
        (CodeBlockTheme::Catppuccin, true) => (SPEC_CATPPUCCIN_MOCHA, T_CAT_MOCHA.clone()),
        (CodeBlockTheme::Catppuccin, false) => (SPEC_CATPPUCCIN_LATTE, T_CAT_LATTE.clone()),
        (CodeBlockTheme::TokyoNight, _) => (SPEC_TOKYO_NIGHT, T_TOKYO.clone()),
        (CodeBlockTheme::Nord, _) => (SPEC_NORD, T_NORD.clone()),
        (CodeBlockTheme::Dracula, _) => (SPEC_DRACULA, T_DRACULA.clone()),
        (CodeBlockTheme::Solarized, true) => (SPEC_SOLARIZED_DARK, T_SOL_DARK.clone()),
        (CodeBlockTheme::Solarized, false) => (SPEC_SOLARIZED_LIGHT, T_SOL_LIGHT.clone()),
    };

    CodeBlockSurface {
        highlight_theme: hl,
        bg: spec.bg,
        fg: spec.fg,
        border: spec.border,
        badge_bg: spec.badge_bg,
        muted_fg: spec.comment,
        is_dark: spec.is_dark,
    }
}
