use super::*;

#[test]
fn desktop_preferences_roundtrip_on_disk()
{
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("desktop-prefs.json");
    let prefs = DesktopPreferences {
        theme_mode: ThemeMode::Dark,
        theme_preset: ThemePreset::Slate,
        code_block_theme: CodeBlockTheme::TokyoNight,
        accent_color: AccentColor::Emerald,
        language: Language::English,
        startup_screen: StartupScreenMode::LastOpened,
        follow_up_mode: FollowUpMode::Steer,
        reading_density: ReadingDensity::Compact,
        ui_font_size_px: 15,
        code_font_size_px: 14,
        terminal_font_size_px: 16,
        reduce_motion: true,
        reduce_motion_mode: ReduceMotionMode::On,
        streamer_mode: true,
        activity_display_mode: ActivityDisplayMode::FinalResponseOnly,
        send_shortcut: SendShortcutMode::CtrlEnterNewline,
        code_block_wrap: false,
        keep_daemon_running_on_quit: false,
        notify_on_completion: true,
        notify_on_approval: false,
        notify_on_question: false,
        notify_on_dot: true,
        notification_sound: NotificationSound::Chime,
        mute_notify_when_focused: true,
        inspector_width_px: 540,
        ..Default::default()
    };
    prefs.save_to(&path).unwrap();
    let loaded = DesktopPreferences::load_from(&path);
    assert_eq!(loaded, prefs);
    assert_eq!(parse_hex_rgb("#10a37f"), Some(0x10A37F));
    assert_eq!(format_hex_rgb(0x10A37F), "#10A37F");
}
