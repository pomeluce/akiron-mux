//! Persisted Desktop Client UI preferences aligned with ChatGPT / Codex Desktop (`9a`–`9c`).

mod enums;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::i18n::Language;
use crate::theme::ThemeMode;

pub use enums::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSshHost
{
    pub target: String,
    #[serde(default)]
    pub remote_bin: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWindowBounds
{
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopPreferences
{
    // ---- General & Editor (`9a`) ----
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub startup_screen: StartupScreenMode,
    #[serde(default)]
    pub last_opened_thread_id: Option<String>,
    #[serde(default = "default_true")]
    pub show_context_usage: bool,
    #[serde(default)]
    pub send_shortcut: SendShortcutMode,
    #[serde(default)]
    pub follow_up_mode: FollowUpMode,
    #[serde(default)]
    pub activity_display_mode: ActivityDisplayMode,
    #[serde(default = "default_true")]
    pub code_block_wrap: bool,
    #[serde(default)]
    pub window_close_action: WindowCloseAction,
    #[serde(default)]
    pub window_titlebar_style: WindowTitlebarStyle,
    #[serde(default = "default_true")]
    pub keep_daemon_running_on_quit: bool,

    // ---- Appearance (`9b`) ----
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub theme_preset: ThemePreset,
    #[serde(default)]
    pub code_block_theme: CodeBlockTheme,
    #[serde(default)]
    pub accent_color: AccentColor,
    #[serde(default)]
    pub separate_light_dark: bool,
    #[serde(default)]
    pub light_bg_override: Option<u32>,
    #[serde(default)]
    pub light_fg_override: Option<u32>,
    #[serde(default)]
    pub dark_bg_override: Option<u32>,
    #[serde(default)]
    pub dark_fg_override: Option<u32>,
    #[serde(default)]
    pub ui_font_family: String,
    #[serde(default)]
    pub reading_density: ReadingDensity,
    #[serde(default = "default_ui_font_px")]
    pub ui_font_size_px: u8,
    #[serde(default = "default_code_font_px")]
    pub code_font_size_px: u8,
    /// Independent sidebar PTY terminal font size (`10..=24`, default `13`, `#10`).
    #[serde(default = "default_code_font_px")]
    pub terminal_font_size_px: u8,
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(default)]
    pub reduce_motion_mode: ReduceMotionMode,
    #[serde(default)]
    pub ui_font_weight: UiFontWeight,
    #[serde(default = "default_true")]
    pub content_font_same_as_ui: bool,
    #[serde(default)]
    pub content_font_family: String,
    #[serde(default = "default_code_font_family")]
    pub code_font_family: String,
    #[serde(default)]
    pub terminal_font_family: String,
    #[serde(default = "default_true")]
    pub translucent_sidebar: bool,
    #[serde(default)]
    pub windows_backdrop_material: WindowsBackdropMaterial,
    #[serde(default)]
    pub high_contrast: bool,
    /// Continuous visual contrast slider (`0..=100`, default `50`, `#25`).
    #[serde(default = "default_contrast_level")]
    pub contrast_level: u8,
    #[serde(default)]
    pub streamer_mode: bool,
    #[serde(default)]
    pub diff_marker_style: DiffMarkerStyle,
    #[serde(default = "default_true")]
    pub use_pointer_cursor: bool,
    #[serde(default = "default_true")]
    pub spell_check: bool,

    // ---- Notifications (`9c`) ----
    #[serde(default = "default_true")]
    pub notify_on_completion: bool,
    #[serde(default = "default_true")]
    pub notify_on_approval: bool,
    #[serde(default = "default_true")]
    pub notify_on_question: bool,
    #[serde(default)]
    pub notify_on_dot: bool,
    #[serde(default)]
    pub notification_sound: NotificationSound,
    #[serde(default)]
    pub mute_notify_when_focused: bool,

    // ---- Layout ----
    #[serde(default = "default_inspector_width")]
    pub inspector_width_px: u32,
    #[serde(default = "default_files_tree_width")]
    pub files_tree_width_px: u32,
    /// Project IDs expanded in the left sidebar (empty on first run => all projects start collapsed).
    #[serde(default)]
    pub sidebar_expanded_projects: Vec<String>,
    /// Whether the top-level Sessions section is expanded in the left sidebar (expanded by default, `#8`).
    #[serde(default = "default_true")]
    pub sidebar_sessions_expanded: bool,
    /// Whether the top-level Projects section is expanded in the left sidebar (expanded by default, `#8`).
    #[serde(default = "default_true")]
    pub sidebar_projects_expanded: bool,
    /// Whether the Discovered Native History section is expanded in the left sidebar (collapsed by default).
    #[serde(default)]
    pub sidebar_discovered_expanded: bool,
    /// Discovered Native History folder keys expanded in the left sidebar (collapsed by default).
    #[serde(default)]
    pub sidebar_expanded_discovered_groups: Vec<String>,
    /// Persisted session list sort mode (`recent` | `created` | `name` | `manual`, `#5`).
    #[serde(default)]
    pub session_sort_mode: String,
    /// Persisted project list sort mode (`by_project` | `by_activity` | `by_recent` | `manual`, `#5`).
    #[serde(default)]
    pub project_sort_mode: String,
    /// Manual ordering of session thread IDs when `session_sort_mode == "manual"` (`#5`).
    #[serde(default)]
    pub manual_session_order: Vec<String>,
    /// Manual ordering of project IDs when `project_sort_mode == "manual"` (`#5`).
    #[serde(default)]
    pub manual_project_order: Vec<String>,
    /// Persisted main desktop window size, position, and maximized state.
    #[serde(default)]
    pub window_bounds: Option<SavedWindowBounds>,
    /// WSL2 distributions enabled by the user in Settings → Connections → WSL.
    #[serde(default)]
    pub enabled_wsl_distros: Vec<String>,
    /// Saved SSH remote hosts to auto-reconnect in the background on startup (`#32`).
    #[serde(default)]
    pub saved_ssh_hosts: Vec<SavedSshHost>,
    /// Last active Host ID selected by the user (restored automatically on next launch).
    #[serde(default)]
    pub last_active_host_id: Option<String>,
}

fn default_true() -> bool
{
    true
}

fn default_inspector_width() -> u32
{
    520
}

fn default_files_tree_width() -> u32
{
    240
}

fn default_contrast_level() -> u8
{
    50
}

fn default_ui_font_px() -> u8
{
    14
}

fn default_code_font_px() -> u8
{
    13
}

fn default_code_font_family() -> String
{
    String::new()
}

impl Default for DesktopPreferences
{
    fn default() -> Self
    {
        Self {
            language: Language::ZhCn,
            startup_screen: StartupScreenMode::NewChat,
            last_opened_thread_id: None,
            show_context_usage: true,
            send_shortcut: SendShortcutMode::EnterToSend,
            follow_up_mode: FollowUpMode::Queue,
            activity_display_mode: ActivityDisplayMode::CompactCollapsed,
            code_block_wrap: true,
            window_close_action: WindowCloseAction::MinimizeToTray,
            window_titlebar_style: WindowTitlebarStyle::Native,
            keep_daemon_running_on_quit: true,
            theme_mode: ThemeMode::System,
            theme_preset: ThemePreset::Neutral,
            code_block_theme: CodeBlockTheme::Auto,
            accent_color: AccentColor::Default,
            separate_light_dark: false,
            light_bg_override: None,
            light_fg_override: None,
            dark_bg_override: None,
            dark_fg_override: None,
            ui_font_family: String::new(),
            reading_density: ReadingDensity::Comfortable,
            ui_font_size_px: default_ui_font_px(),
            code_font_size_px: default_code_font_px(),
            terminal_font_size_px: default_code_font_px(),
            reduce_motion: false,
            reduce_motion_mode: ReduceMotionMode::System,
            ui_font_weight: UiFontWeight::Regular,
            content_font_same_as_ui: true,
            content_font_family: String::new(),
            code_font_family: default_code_font_family(),
            terminal_font_family: String::new(),
            translucent_sidebar: true,
            windows_backdrop_material: WindowsBackdropMaterial::Mica,
            high_contrast: false,
            contrast_level: default_contrast_level(),
            streamer_mode: false,
            diff_marker_style: DiffMarkerStyle::Classic,
            use_pointer_cursor: true,
            spell_check: true,
            notify_on_completion: true,
            notify_on_approval: true,
            notify_on_question: true,
            notify_on_dot: false,
            notification_sound: NotificationSound::Subtle,
            mute_notify_when_focused: false,
            inspector_width_px: default_inspector_width(),
            files_tree_width_px: default_files_tree_width(),
            sidebar_expanded_projects: Vec::new(),
            sidebar_sessions_expanded: true,
            sidebar_projects_expanded: true,
            sidebar_discovered_expanded: false,
            sidebar_expanded_discovered_groups: Vec::new(),
            session_sort_mode: String::new(),
            project_sort_mode: String::new(),
            manual_session_order: Vec::new(),
            manual_project_order: Vec::new(),
            window_bounds: None,
            enabled_wsl_distros: Vec::new(),
            saved_ssh_hosts: Vec::new(),
            last_active_host_id: None,
        }
    }
}

impl DesktopPreferences
{
    pub fn effective_reduce_motion(&self) -> bool
    {
        match self.reduce_motion_mode {
            ReduceMotionMode::On => true,
            ReduceMotionMode::Off => false,
            ReduceMotionMode::System => self.reduce_motion,
        }
    }

    pub fn effective_ui_font_px(&self) -> f32
    {
        f32::from(self.ui_font_size_px.clamp(11, 20))
    }

    pub fn default_path() -> PathBuf
    {
        dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("akmux").join("desktop-prefs.json")
    }

    pub fn load_from(path: &std::path::Path) -> Self
    {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()>
    {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        std::fs::write(path, bytes)
    }
}

pub fn parse_hex_rgb(raw: &str) -> Option<u32>
{
    let cleaned = raw.trim().trim_start_matches('#');
    if cleaned.len() != 6 || !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(cleaned, 16).ok()
}

pub fn format_hex_rgb(val: u32) -> String
{
    format!("#{:06X}", val & 0x00FF_FFFF)
}
