//! OSR pointer, wheel, keyboard, and IME input event translation for the active CEF browser host.

use std::os::raw::c_int;

use cef_dll_sys::{cef_key_event_t, cef_key_event_type_t, cef_mouse_button_type_t, cef_mouse_event_t, cef_range_t};

use crate::handlers::SharedHostState;
use crate::loader::{CefApi, OwnedCefString};
use crate::session::with_active_browser_host;

pub fn send_mouse_click(state: &SharedHostState, x: c_int, y: c_int, button: &str)
{
    let btn = match button {
        "right" => cef_mouse_button_type_t::CEF_MOUSE_BUTTON_RIGHT,
        "middle" => cef_mouse_button_type_t::CEF_MOUSE_BUTTON_MIDDLE,
        _ => cef_mouse_button_type_t::CEF_MOUSE_BUTTON_LEFT,
    };
    with_active_browser_host(state, |host| unsafe {
        if let Some(set_focus) = (*host).set_focus {
            set_focus(host, 1);
        }
        let ev = cef_mouse_event_t { x, y, modifiers: 0 };
        if let Some(click) = (*host).send_mouse_click_event {
            click(host, &ev, btn, 0, 1);
            click(host, &ev, btn, 1, 1);
        }
    });
}

pub fn send_mouse_move(state: &SharedHostState, x: c_int, y: c_int)
{
    with_active_browser_host(state, |host| unsafe {
        let ev = cef_mouse_event_t { x, y, modifiers: 0 };
        if let Some(mv) = (*host).send_mouse_move_event {
            mv(host, &ev, 0);
        }
    });
}

pub fn send_mouse_wheel(state: &SharedHostState, x: c_int, y: c_int, dx: c_int, dy: c_int)
{
    with_active_browser_host(state, |host| unsafe {
        let ev = cef_mouse_event_t { x, y, modifiers: 0 };
        if let Some(wh) = (*host).send_mouse_wheel_event {
            wh(host, &ev, dx, dy);
        }
    });
}

pub fn send_key_down(state: &SharedHostState, key: &str, text: Option<&str>)
{
    let (vk, char_code): (c_int, u16) = match key {
        "Enter" | "Return" => (13, b'\r' as u16),
        "Backspace" => (8, 0),
        "Delete" => (46, 0),
        "Tab" => (9, b'\t' as u16),
        "Escape" => (27, 0),
        "ArrowUp" => (38, 0),
        "ArrowDown" => (40, 0),
        "ArrowLeft" => (37, 0),
        "ArrowRight" => (39, 0),
        "Home" => (36, 0),
        "End" => (35, 0),
        "PageUp" => (33, 0),
        "PageDown" => (34, 0),
        " " | "Space" => (32, b' ' as u16),
        _ => (0, text.and_then(|t| t.encode_utf16().next()).unwrap_or(0)),
    };

    with_active_browser_host(state, |host| unsafe {
        if let Some(send_key) = (*host).send_key_event {
            let mut down: cef_key_event_t = std::mem::zeroed();
            down.size = std::mem::size_of::<cef_key_event_t>();
            down.type_ = cef_key_event_type_t::CEF_KEY_EVENT_RAWKEYDOWN;
            down.windows_key_code = vk;
            down.native_key_code = vk;
            send_key(host, &down);

            if char_code != 0 {
                let mut ch: cef_key_event_t = std::mem::zeroed();
                ch.size = std::mem::size_of::<cef_key_event_t>();
                ch.type_ = cef_key_event_type_t::CEF_KEY_EVENT_CHAR;
                ch.windows_key_code = char_code as c_int;
                ch.character = char_code;
                ch.unmodified_character = char_code;
                send_key(host, &ch);
            }

            let mut up: cef_key_event_t = std::mem::zeroed();
            up.size = std::mem::size_of::<cef_key_event_t>();
            up.type_ = cef_key_event_type_t::CEF_KEY_EVENT_KEYUP;
            up.windows_key_code = vk;
            up.native_key_code = vk;
            send_key(host, &up);
        }
    });
}

pub fn commit_ime_text(api: &CefApi, state: &SharedHostState, text: &str)
{
    if text.is_empty() {
        return;
    }
    with_active_browser_host(state, |host| unsafe {
        if let Some(ime_commit) = (*host).ime_commit_text {
            let s = OwnedCefString::new(api, text);
            let range = cef_range_t { from: u32::MAX, to: u32::MAX };
            ime_commit(host, s.as_ptr(), &range, 0);
        }
    });
}
