//! Linux StatusNotifierItem + Canonical DBusMenu tray implementation.

use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};

use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::{interface, Connection};

use super::{build_tray_menu_model, DesktopTrayEvent, SharedTrayMenuState, TrayMenuEntry};

pub(super) const TRAY_PNG_32: &[u8] = include_bytes!("../../../../assets/icons/32x32.png");
pub(super) const TRAY_PNG_128: &[u8] = include_bytes!("../../../../assets/icons/128x128.png");

type IconPixmap = (i32, i32, Vec<u8>);
type ToolTipTuple = (String, Vec<IconPixmap>, String, String);
type MenuLayoutNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

pub(crate) fn decode_icon_argb32(png_bytes: &[u8]) -> Option<IconPixmap>
{
    let rgba = image::load_from_memory(png_bytes).ok()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 || w > 256 || h > 256 {
        return None;
    }
    let mut argb = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for px in rgba.pixels() {
        // SNI IconPixmap uses network byte order (big-endian): A, R, G, B
        argb.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
    }
    Some((w as i32, h as i32, argb))
}

struct DesktopSni
{
    icon_pixmap: Vec<IconPixmap>,
    tx: mpsc::Sender<DesktopTrayEvent>,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl DesktopSni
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
        "AkironMux"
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
        ("akiron-mux".into(), self.icon_pixmap.clone(), "AkironMux".into(), "AkironMux".into())
    }

    fn activate(&self, _x: i32, _y: i32)
    {
        let _ = self.tx.send(DesktopTrayEvent::ShowWindow);
    }

    fn secondary_activate(&self, _x: i32, _y: i32)
    {
        let _ = self.tx.send(DesktopTrayEvent::ShowWindow);
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}
}

struct DesktopDbusMenu
{
    tx: mpsc::Sender<DesktopTrayEvent>,
    menu_state: Arc<Mutex<SharedTrayMenuState>>,
}

fn prop_str(v: &str) -> OwnedValue
{
    Value::from(v).try_to_owned().expect("owned string")
}

fn prop_bool(v: bool) -> OwnedValue
{
    Value::from(v).try_to_owned().expect("owned bool")
}

fn entry_props(entry: &TrayMenuEntry) -> HashMap<String, OwnedValue>
{
    let mut props: HashMap<String, OwnedValue> = HashMap::new();
    if entry.is_separator {
        props.insert("type".into(), prop_str("separator"));
        props.insert("visible".into(), prop_bool(true));
    } else {
        props.insert("label".into(), prop_str(&entry.label));
        props.insert("enabled".into(), prop_bool(entry.enabled));
        props.insert("visible".into(), prop_bool(true));
        if !entry.children.is_empty() {
            props.insert("children-display".into(), prop_str("submenu"));
        }
    }
    props
}

fn entry_to_dbus_node(entry: &TrayMenuEntry, depth: i32) -> OwnedValue
{
    let props = entry_props(entry);
    let children: Vec<OwnedValue> = if depth == 0 {
        Vec::new()
    } else {
        let next_depth = if depth < 0 { -1 } else { depth - 1 };
        entry.children.iter().map(|c| entry_to_dbus_node(c, next_depth)).collect()
    };
    Value::from((entry.id, props, children)).try_to_owned().expect("owned menu node")
}

fn find_entry(entries: &[TrayMenuEntry], id: i32) -> Option<&TrayMenuEntry>
{
    for e in entries {
        if e.id == id {
            return Some(e);
        }
        if let Some(child) = find_entry(&e.children, id) {
            return Some(child);
        }
    }
    None
}

#[interface(name = "com.canonical.dbusmenu")]
impl DesktopDbusMenu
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

    #[zbus(signal)]
    async fn layout_updated(emitter: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;

    fn get_layout(&self, parent_id: i32, recursion_depth: i32, _property_names: Vec<String>) -> (u32, MenuLayoutNode)
    {
        let (rev, entries) = self
            .menu_state
            .lock()
            .map(|st| (st.revision, build_tray_menu_model(&st.snapshot)))
            .unwrap_or_else(|_| (1, build_tray_menu_model(&super::TrayMenuSnapshot::default())));

        if parent_id == 0 {
            let mut root_props: HashMap<String, OwnedValue> = HashMap::new();
            root_props.insert("children-display".into(), prop_str("submenu"));
            let child_depth = if recursion_depth < 0 { -1 } else { recursion_depth.saturating_sub(1) };
            let children: Vec<OwnedValue> = if recursion_depth == 0 {
                Vec::new()
            } else {
                entries.iter().map(|e| entry_to_dbus_node(e, child_depth)).collect()
            };
            return (rev, (0, root_props, children));
        }

        if let Some(target) = find_entry(&entries, parent_id) {
            let props = entry_props(target);
            let child_depth = if recursion_depth < 0 { -1 } else { recursion_depth.saturating_sub(1) };
            let children: Vec<OwnedValue> = if recursion_depth == 0 {
                Vec::new()
            } else {
                target.children.iter().map(|c| entry_to_dbus_node(c, child_depth)).collect()
            };
            return (rev, (parent_id, props, children));
        }

        (rev, (parent_id, HashMap::new(), Vec::new()))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)>
    {
        let entries = self
            .menu_state
            .lock()
            .map(|st| build_tray_menu_model(&st.snapshot))
            .unwrap_or_else(|_| build_tray_menu_model(&super::TrayMenuSnapshot::default()));
        ids.into_iter()
            .map(|id| {
                let props = find_entry(&entries, id).map(entry_props).unwrap_or_default();
                (id, props)
            })
            .collect()
    }

    fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32)
    {
        if event_id != "clicked" {
            return;
        }
        match id {
            11 => {
                let _ = self.tx.send(DesktopTrayEvent::NewChat);
            }
            12 => {
                let _ = self.tx.send(DesktopTrayEvent::ShowWindow);
            }
            14 => {
                let _ = self.tx.send(DesktopTrayEvent::QuitApp);
            }
            other => {
                let target_tid = self.menu_state.lock().ok().and_then(|st| {
                    let entries = build_tray_menu_model(&st.snapshot);
                    find_entry(&entries, other).and_then(|e| e.thread_id.clone())
                });
                if let Some(tid) = target_tid {
                    let _ = self.tx.send(DesktopTrayEvent::OpenThread(tid));
                }
            }
        }
    }

    fn about_to_show(&self, _id: i32) -> bool
    {
        true
    }
}

pub async fn run_desktop_sni_tray(
    tx: mpsc::Sender<DesktopTrayEvent>,
    menu_state: Arc<Mutex<SharedTrayMenuState>>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    mut update_rx: tokio::sync::watch::Receiver<u32>,
    active: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
{
    let conn = Connection::session().await?;
    let bus_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    conn.request_name(bus_name.as_str()).await?;

    let mut pixmaps = Vec::new();
    if let Some(p32) = decode_icon_argb32(TRAY_PNG_32) {
        pixmaps.push(p32);
    }
    if let Some(p128) = decode_icon_argb32(TRAY_PNG_128) {
        pixmaps.push(p128);
    }

    let sni = DesktopSni {
        icon_pixmap: pixmaps,
        tx: tx.clone(),
    };
    let menu = DesktopDbusMenu { tx, menu_state };
    conn.object_server().at("/StatusNotifierItem", sni).await?;
    conn.object_server().at("/MenuBar", menu).await?;

    let registered = conn
        .call_method(
            Some("org.kde.StatusNotifierWatcher"),
            "/StatusNotifierWatcher",
            Some("org.kde.StatusNotifierWatcher"),
            "RegisterStatusNotifierItem",
            &(bus_name.as_str(),),
        )
        .await
        .is_ok();
    active.store(registered, std::sync::atomic::Ordering::SeqCst);

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        tokio::select! {
            res = shutdown_rx.changed() => {
                if res.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            res = update_rx.changed() => {
                if res.is_err() {
                    break;
                }
                let rev = *update_rx.borrow();
                if let Ok(iface_ref) = conn.object_server().interface::<_, DesktopDbusMenu>("/MenuBar").await {
                    let _ = DesktopDbusMenu::layout_updated(iface_ref.signal_emitter(), rev, 0).await;
                }
            }
        }
    }
    active.store(false, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}
