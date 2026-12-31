//! Preference option enums for reading density, composer behavior, appearance, and notifications.

use serde::{Deserialize, Serialize};

use crate::i18n::Language;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadingDensity
{
    Compact,
    #[default]
    Comfortable,
    Relaxed,
}

impl ReadingDensity
{
    pub fn base_font_px(self) -> f32
    {
        match self {
            Self::Compact => 13.0,
            Self::Comfortable => 14.0,
            Self::Relaxed => 15.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityDisplayMode
{
    #[default]
    CompactCollapsed,
    AlwaysExpanded,
    FinalResponseOnly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendShortcutMode
{
    /// `Enter` sends, `Shift+Enter` inserts newline.
    #[default]
    EnterToSend,
    /// `Enter` sends, `Ctrl+Enter` / `Cmd+Enter` inserts newline (`9a`).
    CtrlEnterNewline,
    /// Always require `Ctrl+Enter` / `Cmd+Enter` to send; `Enter` inserts newline.
    ModEnterToSend,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupScreenMode
{
    #[default]
    NewChat,
    LastOpened,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowCloseAction
{
    #[default]
    MinimizeToTray,
    QuitApp,
}

/// Window titlebar & decoration style on Linux (Windows always uses Integrated CSD; macOS uses native traffic lights).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowTitlebarStyle
{
    /// System/compositor-managed window decorations (SSD) without embedded top-right buttons.
    #[default]
    Native,
    /// Client-side integrated titlebar (CSD) with embedded Min/Max/Close controls in the top-right bar.
    Custom,
}

/// Native Windows 11 DWM backdrop material used when `translucent_sidebar` is enabled (`#30`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsBackdropMaterial
{
    /// Windows 11 Mica (`DWMSBT_MAINWINDOW`) — subtle desktop-wallpaper-tinted glass (default).
    #[default]
    Mica,
    /// Windows 11 Mica Alt (`DWMSBT_TABBEDWINDOW`) — deeper tabbed-window Mica material.
    MicaAlt,
    /// Windows 11 Acrylic (`DWMSBT_TRANSIENTWINDOW`) — frosted real-time behind-window blur.
    Acrylic,
}

impl WindowsBackdropMaterial
{
    pub const ALL: [Self; 3] = [Self::Mica, Self::MicaAlt, Self::Acrylic];

    pub fn key(self) -> &'static str
    {
        match self {
            Self::Mica => "mica",
            Self::MicaAlt => "mica_alt",
            Self::Acrylic => "acrylic",
        }
    }

    pub fn from_key(key: &str) -> Self
    {
        match key {
            "mica_alt" => Self::MicaAlt,
            "acrylic" => Self::Acrylic,
            _ => Self::Mica,
        }
    }

    pub fn display_name(self, lang: Language) -> &'static str
    {
        match (self, lang) {
            (Self::Mica, Language::ZhCn) => "云母 Mica（默认）",
            (Self::Mica, Language::English) => "Mica (Default)",
            (Self::MicaAlt, Language::ZhCn) => "云母加深 Mica Alt",
            (Self::MicaAlt, Language::English) => "Mica Alt",
            (Self::Acrylic, Language::ZhCn) => "亚克力 Acrylic",
            (Self::Acrylic, Language::English) => "Acrylic",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowUpMode
{
    #[default]
    Queue,
    Steer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeBlockTheme
{
    #[default]
    Auto,
    OneDark,
    GitHub,
    Catppuccin,
    TokyoNight,
    Nord,
    Dracula,
    Solarized,
}

impl CodeBlockTheme
{
    pub const ALL: [Self; 8] = [
        Self::Auto,
        Self::OneDark,
        Self::GitHub,
        Self::Catppuccin,
        Self::TokyoNight,
        Self::Nord,
        Self::Dracula,
        Self::Solarized,
    ];

    pub fn key(self) -> &'static str
    {
        match self {
            Self::Auto => "auto",
            Self::OneDark => "one_dark",
            Self::GitHub => "github",
            Self::Catppuccin => "catppuccin",
            Self::TokyoNight => "tokyo_night",
            Self::Nord => "nord",
            Self::Dracula => "dracula",
            Self::Solarized => "solarized",
        }
    }

    pub fn from_key(key: &str) -> Self
    {
        match key {
            "one_dark" => Self::OneDark,
            "github" => Self::GitHub,
            "catppuccin" => Self::Catppuccin,
            "tokyo_night" => Self::TokyoNight,
            "nord" => Self::Nord,
            "dracula" => Self::Dracula,
            "solarized" => Self::Solarized,
            _ => Self::Auto,
        }
    }

    pub fn display_name(self, lang: Language) -> &'static str
    {
        match (self, lang) {
            (Self::Auto, Language::ZhCn) => "跟随主题（默认）",
            (Self::Auto, Language::English) => "Auto (Default)",
            (Self::OneDark, _) => "One Dark Pro",
            (Self::GitHub, _) => "GitHub",
            (Self::Catppuccin, _) => "Catppuccin",
            (Self::TokyoNight, _) => "Tokyo Night",
            (Self::Nord, _) => "Nord",
            (Self::Dracula, _) => "Dracula",
            (Self::Solarized, _) => "Solarized",
        }
    }

    pub fn preview_swatch_hex(self, is_dark: bool) -> u32
    {
        match self {
            Self::Auto => {
                if is_dark {
                    0x0D0D0D
                } else {
                    0xF9F9F9
                }
            }
            Self::OneDark => 0x282C34,
            Self::GitHub => {
                if is_dark {
                    0x0D1117
                } else {
                    0xF6F8FA
                }
            }
            Self::Catppuccin => {
                if is_dark {
                    0x1E1E2E
                } else {
                    0xEFF1F5
                }
            }
            Self::TokyoNight => 0x1A1B26,
            Self::Nord => 0x2E3440,
            Self::Dracula => 0x282A36,
            Self::Solarized => {
                if is_dark {
                    0x002B36
                } else {
                    0xFDF6E3
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset
{
    #[default]
    Neutral,
    Slate,
    Warm,
    Midnight,
    HighContrast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor
{
    #[default]
    Default,
    Emerald,
    Blue,
    Violet,
    Amber,
    Rose,
}

impl AccentColor
{
    pub fn rgb_hex(self, is_dark: bool) -> (u32, u32)
    {
        match self {
            // Default ChatGPT / Codex Desktop crisp blue highlight (`#22`)
            Self::Default | Self::Blue => (if is_dark { 0x3B82F6 } else { 0x0285FF }, 0xFFFFFF),
            Self::Emerald => (0x10A37F, 0xFFFFFF),
            Self::Violet => (if is_dark { 0x8B5CF6 } else { 0x7C3AED }, 0xFFFFFF),
            Self::Amber => (0xD97706, 0xFFFFFF),
            Self::Rose => (0xE11D48, 0xFFFFFF),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReduceMotionMode
{
    #[default]
    System,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFontWeight
{
    #[default]
    Regular,
    Medium,
    Semibold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffMarkerStyle
{
    #[default]
    Classic,
    ColorBar,
    Minimal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationSound
{
    None,
    #[default]
    Subtle,
    Chime,
}
