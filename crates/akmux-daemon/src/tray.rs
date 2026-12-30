//! Daemon-hosted Cross-Platform System Tray (`#11`).
//!
//! When `akmuxd serve` runs in a graphical desktop session, it registers a lightweight
//! system tray icon so closing the `akmux` desktop window releases GPU/UI memory while
//! keeping a native tray entry to reopen `akmux` or cleanly shut down `akmuxd`.
//!
//! - **Linux (Wayland/Niri/Waybar/Quickshell/KDE/GNOME)**: pure-Rust D-Bus
//!   `org.kde.StatusNotifierItem` + `com.canonical.dbusmenu` over `zbus` (zero GTK/C deps).
//! - **Headless / SSH / WSL / Tests**: detects absence of session bus / graphical display
//!   and exits cleanly without errors or warnings.

use std::sync::Arc;

use crate::engine::DaemonEngine;

/// Returns whether the Linux daemon-hosted SNI tray should be spawned for the given environment.
/// Skips WSL (including WSLg where display/D-Bus vars may be set without an SNI host),
/// SSH sessions, and headless environments lacking a graphical display or D-Bus session bus.
#[cfg(target_os = "linux")]
fn should_spawn_linux_tray(is_wsl: bool, ssh_connection: Option<&str>, ssh_tty: Option<&str>, wayland: Option<&str>, display: Option<&str>, dbus_addr: Option<&str>) -> bool
{
    let non_empty = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
    if is_wsl || non_empty(ssh_connection) || non_empty(ssh_tty) {
        return false;
    }
    (non_empty(wayland) || non_empty(display)) && non_empty(dbus_addr)
}

/// Spawns the background system tray task if running in a graphical session.
/// Automatically skips headless SSH/WSL/CI environments.
pub fn spawn_daemon_tray(engine: Arc<DaemonEngine>)
{
    #[cfg(target_os = "linux")]
    {
        let is_wsl = crate::engine::is_wsl_linux_environment();
        let ssh_connection = std::env::var("SSH_CONNECTION").ok();
        let ssh_tty = std::env::var("SSH_TTY").ok();
        let wayland_display = std::env::var("WAYLAND_DISPLAY").ok();
        let display = std::env::var("DISPLAY").ok();
        let dbus_addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        if !should_spawn_linux_tray(
            is_wsl,
            ssh_connection.as_deref(),
            ssh_tty.as_deref(),
            wayland_display.as_deref(),
            display.as_deref(),
            dbus_addr.as_deref(),
        ) {
            return;
        }
        tokio::spawn(async move {
            if let Err(err) = linux_sni::run_sni_tray(engine).await {
                eprintln!("akmuxd: system tray unavailable ({err})");
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = engine;
    }
}

/// Locates and launches the `akmux` desktop binary detached from the daemon process.
pub fn launch_desktop_gui()
{
    let candidate = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            let dir = exe.parent()?;
            let bin_name = if cfg!(windows) { "akmux.exe" } else { "akmux" };
            let sibling = dir.join(bin_name);
            if sibling.is_file() {
                Some(sibling)
            } else {
                None
            }
        })
        .unwrap_or_else(|| std::path::PathBuf::from(if cfg!(windows) { "akmux.exe" } else { "akmux" }));

    let mut cmd = std::process::Command::new(candidate);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Ok(mut child) = cmd.spawn() {
        // Reap spawned GUI process on a lightweight thread to prevent Linux `<defunct>` zombies (`P1-6`).
        let _ = std::thread::Builder::new().name("akmux-gui-reap".into()).spawn(move || {
            let _ = child.wait();
        });
    }
}

#[cfg(target_os = "linux")]
mod linux_sni
{
    use std::collections::HashMap;
    use std::sync::Arc;

    use zbus::zvariant::{ObjectPath, OwnedValue, Value};
    use zbus::{interface, Connection};

    use super::launch_desktop_gui;
    use crate::engine::DaemonEngine;

    const TRAY_PNG_32: &[u8] = include_bytes!("../../../assets/icons/32x32.png");
    const TRAY_PNG_128: &[u8] = include_bytes!("../../../assets/icons/128x128.png");

    type IconPixmap = (i32, i32, Vec<u8>);
    type ToolTipTuple = (String, Vec<IconPixmap>, String, String);
    type MenuLayoutNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

    struct AkironMuxSni
    {
        icon_pixmap: Vec<IconPixmap>,
        title: String,
    }

    #[interface(name = "org.kde.StatusNotifierItem")]
    impl AkironMuxSni
    {
        #[zbus(property)]
        fn category(&self) -> &str
        {
            "ApplicationStatus"
        }

        #[zbus(property)]
        fn id(&self) -> &str
        {
            "akiron-mux"
        }

        #[zbus(property)]
        fn title(&self) -> &str
        {
            &self.title
        }

        #[zbus(property)]
        fn status(&self) -> &str
        {
            "Active"
        }

        #[zbus(property)]
        fn window_id(&self) -> i32
        {
            0
        }

        #[zbus(property)]
        fn icon_name(&self) -> &str
        {
            // Leave IconName empty so SNI hosts (Waybar, Quickshell, KDE) render our bundled ARGB32 IconPixmap cleanly.
            ""
        }

        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<IconPixmap>
        {
            self.icon_pixmap.clone()
        }

        #[zbus(property)]
        fn item_is_menu(&self) -> bool
        {
            false
        }

        #[zbus(property)]
        fn menu(&self) -> ObjectPath<'static>
        {
            ObjectPath::from_static_str_unchecked("/MenuBar")
        }

        #[zbus(property)]
        fn tool_tip(&self) -> ToolTipTuple
        {
            ("akiron-mux".into(), self.icon_pixmap.clone(), "AkironMux".into(), "AkironMux Daemon Running".into())
        }

        fn activate(&self, _x: i32, _y: i32)
        {
            launch_desktop_gui();
        }

        fn secondary_activate(&self, _x: i32, _y: i32)
        {
            launch_desktop_gui();
        }

        fn context_menu(&self, _x: i32, _y: i32) {}

        fn scroll(&self, _delta: i32, _orientation: &str) {}
    }

    struct AkironMuxDbusMenu
    {
        engine: Arc<DaemonEngine>,
    }

    fn prop_str(v: &str) -> OwnedValue
    {
        Value::from(v).try_to_owned().expect("owned string")
    }

    fn prop_bool(v: bool) -> OwnedValue
    {
        Value::from(v).try_to_owned().expect("owned bool")
    }

    fn make_menu_item(id: i32, label: &str, enabled: bool) -> OwnedValue
    {
        let mut props: HashMap<String, OwnedValue> = HashMap::new();
        props.insert("label".into(), prop_str(label));
        props.insert("enabled".into(), prop_bool(enabled));
        props.insert("visible".into(), prop_bool(true));
        let children: Vec<OwnedValue> = Vec::new();
        Value::from((id, props, children)).try_to_owned().expect("owned menu node")
    }

    fn make_separator(id: i32) -> OwnedValue
    {
        let mut props: HashMap<String, OwnedValue> = HashMap::new();
        props.insert("type".into(), prop_str("separator"));
        props.insert("visible".into(), prop_bool(true));
        let children: Vec<OwnedValue> = Vec::new();
        Value::from((id, props, children)).try_to_owned().expect("owned separator")
    }

    #[interface(name = "com.canonical.dbusmenu")]
    impl AkironMuxDbusMenu
    {
        #[zbus(property)]
        fn version(&self) -> u32
        {
            3
        }

        #[zbus(property)]
        fn text_direction(&self) -> &str
        {
            "ltr"
        }

        #[zbus(property)]
        fn status(&self) -> &str
        {
            "normal"
        }

        fn get_layout(&self, _parent_id: i32, _recursion_depth: i32, _property_names: Vec<String>) -> (u32, MenuLayoutNode)
        {
            let mut root_props: HashMap<String, OwnedValue> = HashMap::new();
            root_props.insert("children-display".into(), prop_str("submenu"));
            let children = vec![
                make_menu_item(1, "打开 AkironMux / Open AkironMux", true),
                make_menu_item(2, "akmuxd 后台运行中 / Daemon Running", false),
                make_separator(3),
                make_menu_item(4, "停止后台服务 / Stop Daemon", true),
            ];
            (1, (0, root_props, children))
        }

        fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)>
        {
            ids.into_iter()
                .map(|id| {
                    let mut m = HashMap::new();
                    match id {
                        1 => {
                            m.insert("label".into(), prop_str("打开 AkironMux / Open AkironMux"));
                            m.insert("enabled".into(), prop_bool(true));
                        }
                        2 => {
                            m.insert("label".into(), prop_str("akmuxd 后台运行中 / Daemon Running"));
                            m.insert("enabled".into(), prop_bool(false));
                        }
                        3 => {
                            m.insert("type".into(), prop_str("separator"));
                        }
                        4 => {
                            m.insert("label".into(), prop_str("停止后台服务 / Stop Daemon"));
                            m.insert("enabled".into(), prop_bool(true));
                        }
                        _ => {}
                    }
                    (id, m)
                })
                .collect()
        }

        fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32)
        {
            if event_id != "clicked" {
                return;
            }
            match id {
                1 => launch_desktop_gui(),
                4 => self.engine.request_shutdown(),
                _ => {}
            }
        }

        fn about_to_show(&self, _id: i32) -> bool
        {
            false
        }
    }

    pub async fn run_sni_tray(engine: Arc<DaemonEngine>) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
    {
        let conn = Connection::session().await?;
        let bus_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        conn.request_name(bus_name.as_str()).await?;

        let mut pixmaps = Vec::new();
        if let Some(p32) = decode_png_to_sni_argb32(TRAY_PNG_32) {
            pixmaps.push(p32);
        }
        if let Some(p128) = decode_png_to_sni_argb32(TRAY_PNG_128) {
            pixmaps.push(p128);
        }
        if pixmaps.is_empty() {
            pixmaps.push(fallback_argb32_icon());
        }
        let sni = AkironMuxSni {
            icon_pixmap: pixmaps,
            title: "AkironMux".into(),
        };
        let menu = AkironMuxDbusMenu { engine: engine.clone() };
        conn.object_server().at("/StatusNotifierItem", sni).await?;
        conn.object_server().at("/MenuBar", menu).await?;

        let _ = conn
            .call_method(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                Some("org.kde.StatusNotifierWatcher"),
                "RegisterStatusNotifierItem",
                &(bus_name.as_str(),),
            )
            .await;

        let mut shutdown_rx = engine.subscribe_shutdown();
        while !*shutdown_rx.borrow() {
            if shutdown_rx.changed().await.is_err() {
                break;
            }
        }
        Ok(())
    }

    /// Pure-Rust PNG (8-bit or 16-bit RGB/RGBA) decoder to network-byte-order ARGB32 for SNI `IconPixmap` (`#15b`).
    pub(crate) fn decode_png_to_sni_argb32(png: &[u8]) -> Option<IconPixmap>
    {
        if png.len() < 33 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
            return None;
        }
        let mut pos = 8usize;
        let mut width = 0u32;
        let mut height = 0u32;
        let mut bit_depth = 0u8;
        let mut color_type = 0u8;
        let mut idat = Vec::new();
        while pos + 12 <= png.len() {
            let len = u32::from_be_bytes([png[pos], png[pos + 1], png[pos + 2], png[pos + 3]]) as usize;
            let chunk = &png[pos + 4..pos + 8];
            let data_start = pos + 8;
            let data_end = data_start.checked_add(len)?;
            if data_end + 4 > png.len() {
                break;
            }
            let data = &png[data_start..data_end];
            match chunk {
                b"IHDR" if data.len() >= 13 => {
                    width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                    height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                    bit_depth = data[8];
                    color_type = data[9];
                    let interlace = data[12];
                    if (bit_depth != 8 && bit_depth != 16) || (color_type != 6 && color_type != 2) || interlace != 0 || width == 0 || height == 0 || width > 256 || height > 256 {
                        return None;
                    }
                }
                b"IDAT" => idat.extend_from_slice(data),
                b"IEND" => break,
                _ => {}
            }
            pos = data_end + 4;
        }
        if width == 0 || height == 0 {
            return None;
        }
        let channels: usize = if color_type == 6 { 4 } else { 3 };
        let bytes_per_sample: usize = if bit_depth == 16 { 2 } else { 1 };
        let bpp: usize = channels * bytes_per_sample;
        let stride = (width as usize) * bpp;
        let mut dec = flate2::read::ZlibDecoder::new(idat.as_slice());
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut dec, &mut raw).ok()?;
        if raw.len() < (height as usize) * (stride + 1) {
            return None;
        }
        let mut prev_row = vec![0u8; stride];
        let mut argb = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for y in 0..(height as usize) {
            let row_start = y * (stride + 1);
            let filter = raw[row_start];
            let src = &raw[row_start + 1..row_start + 1 + stride];
            let mut cur = vec![0u8; stride];
            for i in 0..stride {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let b = prev_row[i];
                let c = if i >= bpp { prev_row[i - bpp] } else { 0 };
                let recon = match filter {
                    0 => src[i],
                    1 => src[i].wrapping_add(a),
                    2 => src[i].wrapping_add(b),
                    3 => src[i].wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                    4 => src[i].wrapping_add(paeth(a, b, c)),
                    _ => return None,
                };
                cur[i] = recon;
            }
            for x in 0..(width as usize) {
                let off = x * bpp;
                // For 16-bit big-endian samples, the high byte at offset + 0 is the 8-bit sample.
                let r = cur[off];
                let g = cur[off + bytes_per_sample];
                let b_ch = cur[off + 2 * bytes_per_sample];
                let a_ch = if channels == 4 { cur[off + 3 * bytes_per_sample] } else { 255 };
                argb.extend_from_slice(&[a_ch, r, g, b_ch]);
            }
            prev_row = cur;
        }
        Some((width as i32, height as i32, argb))
    }

    fn paeth(a: u8, b: u8, c: u8) -> u8
    {
        let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
        let p = ia + ib - ic;
        let pa = (p - ia).abs();
        let pb = (p - ib).abs();
        let pc = (p - ic).abs();
        if pa <= pb && pa <= pc {
            a
        } else if pb <= pc {
            b
        } else {
            c
        }
    }

    fn fallback_argb32_icon() -> IconPixmap
    {
        let size = 24usize;
        let mut buf = Vec::with_capacity(size * size * 4);
        for y in 0..size {
            for x in 0..size {
                let dx = x as f32 - 11.5;
                let dy = y as f32 - 11.5;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= 10.5 {
                    buf.extend_from_slice(&[0xFF, 0x17, 0x17, 0x17]);
                } else {
                    buf.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
                }
            }
        }
        (size as i32, size as i32, buf)
    }

    #[cfg(test)]
    mod tests
    {
        use super::*;

        #[test]
        fn decodes_bundled_16bit_app_icons_to_argb32()
        {
            let (w32, h32, buf32) = decode_png_to_sni_argb32(TRAY_PNG_32).expect("32x32 PNG must decode cleanly");
            assert_eq!((w32, h32), (32, 32));
            assert_eq!(buf32.len(), 32 * 32 * 4);
            let non_black_opaque = buf32.as_chunks::<4>().0.iter().filter(|px| px[0] > 0 && (px[1] > 40 || px[2] > 40 || px[3] > 40)).count();
            assert!(non_black_opaque > 20, "tray icon must contain visible non-black app artwork");

            let (w128, h128, buf128) = decode_png_to_sni_argb32(TRAY_PNG_128).expect("128x128 PNG must decode cleanly");
            assert_eq!((w128, h128), (128, 128));
            assert_eq!(buf128.len(), 128 * 128 * 4);
        }

        #[test]
        fn linux_tray_skips_wsl_ssh_and_empty_headless_envs()
        {
            assert!(super::super::should_spawn_linux_tray(
                false,
                None,
                None,
                Some("wayland-0"),
                None,
                Some("unix:path=/run/user/1000/bus")
            ));
            assert!(!super::super::should_spawn_linux_tray(
                true,
                None,
                None,
                Some("wayland-0"),
                Some(":0"),
                Some("unix:path=/run/user/1000/bus")
            ));
            assert!(!super::super::should_spawn_linux_tray(
                false,
                Some("10.0.0.1 54321 10.0.0.2 22"),
                None,
                None,
                Some("localhost:10.0"),
                Some("unix:path=/run/user/1000/bus")
            ));
            assert!(!super::super::should_spawn_linux_tray(
                false,
                None,
                Some("/dev/pts/0"),
                Some("wayland-0"),
                None,
                Some("unix:path=/run/user/1000/bus")
            ));
            assert!(!super::super::should_spawn_linux_tray(
                false,
                None,
                None,
                Some("   "),
                Some(""),
                Some("unix:path=/run/user/1000/bus")
            ));
            assert!(!super::super::should_spawn_linux_tray(false, None, None, Some("wayland-0"), None, Some("")));
        }
    }
}
