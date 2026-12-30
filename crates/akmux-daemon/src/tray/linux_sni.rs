//! Linux StatusNotifierItem + Canonical DBusMenu tray implementation for `akmuxd`.

use std::collections::HashMap;
use std::sync::Arc;

use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::{interface, Connection};

use super::launch_desktop_gui;
use super::png::{decode_png_to_sni_argb32, fallback_argb32_icon, IconPixmap};
use crate::engine::DaemonEngine;

const TRAY_PNG_32: &[u8] = include_bytes!("../../../../assets/icons/32x32.png");
const TRAY_PNG_128: &[u8] = include_bytes!("../../../../assets/icons/128x128.png");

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

#[cfg(test)]
mod tests
{
    use super::{decode_png_to_sni_argb32, TRAY_PNG_128, TRAY_PNG_32};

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
}
