use super::*;

#[test]
fn vt_screen_parses_ansi_colors_cursor_erase_and_osc_title()
{
    let mut vt = VtScreen::new(80, 24);
    vt.feed_bytes(b"\x1b]0;akmux-shell\x07\x1b[1;32mhello\x1b[0m world\r\nline2");
    assert_eq!(vt.title(), "akmux-shell");
    let lines = vt.snapshot_lines(100);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].spans[0].text, "hello");
    assert!(lines[0].spans[0].style.bold);
    assert_eq!(lines[0].spans[0].style.fg, Some(0x16A34A));
    assert_eq!(lines[0].spans[1].text, " world");
    assert_eq!(lines[1].spans[0].text, "line2");
    assert_eq!(lines[1].cursor_col, Some(5));

    vt.feed_bytes(b"\x1b[2K\rreplaced");
    let lines2 = vt.snapshot_lines(100);
    assert_eq!(lines2[1].spans[0].text, "replaced");
}

#[test]
fn encode_terminal_key_maps_ctrl_c_arrows_and_text()
{
    assert_eq!(encode_terminal_key("c", Some("c"), true, false), Some(vec![0x03]));
    assert_eq!(encode_terminal_key("up", None, false, false), Some(b"\x1b[A".to_vec()));
    assert_eq!(encode_terminal_key("enter", None, false, false), Some(vec![b'\r']));
    assert_eq!(encode_terminal_key("a", Some("a"), false, false), Some(b"a".to_vec()));
}
