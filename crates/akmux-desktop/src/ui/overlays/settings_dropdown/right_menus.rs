//! Right Sidebar File Tree and Tab context menus (`#6`, `#13`).

use akmux_protocol::{HostInfo, HostKind};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::i18n::{self, Language};
use crate::theme::NeutralPalette;
use crate::ui::{ActiveOverlay, AkironMuxApp};

impl AkironMuxApp
{
    /// Right-click context menu for Right Sidebar File Tree items (`#13`):
    /// Reveal in system file manager (Local host), Copy Full Path, Copy Relative Path, Cite in Chat.
    pub(in crate::ui) fn overlay_file_tree_context_menu(&self, rel_path: String, is_dir: bool, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let cwd = self.state.active_cwd().unwrap_or_default();
        let full_path = join_host_path(&cwd, &rel_path);
        let reveal_target = self
            .state
            .active_host_info()
            .and_then(|host| resolve_file_manager_path_for_host(host, &full_path, cfg!(target_os = "windows")));

        let full_copy = full_path.clone();
        let rel_copy = rel_path.clone();
        let rel_cite = rel_path.clone();

        self.popover_card(224., p)
            .when_some(reveal_target, |el, full_reveal| {
                el.child(self.menu_item_icon(
                    "ftx-reveal",
                    IconName::FolderOpen,
                    match lang {
                        Language::ZhCn => "在文件管理器中打开",
                        Language::English => "Reveal in File Manager",
                    },
                    p,
                    cx.listener(move |this, _, _, cx| {
                        reveal_in_system_file_manager(&full_reveal, is_dir);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .child(self.menu_item_icon(
                "ftx-copy-full",
                IconName::Copy,
                match lang {
                    Language::ZhCn => "复制完整路径",
                    Language::English => "Copy Full Path",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.copy_to_clipboard(full_copy.clone(), copied_msg, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .child(self.menu_item_icon(
                "ftx-copy-rel",
                IconName::FileText,
                match lang {
                    Language::ZhCn => "复制相对路径",
                    Language::English => "Copy Relative Path",
                },
                p,
                cx.listener(move |this, _, _, cx| {
                    this.copy_to_clipboard(rel_copy.clone(), copied_msg, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when(!is_dir, |el| {
                el.child(div().my_0p5().h(px(1.)).bg(rgb(p.border))).child(self.menu_item_icon(
                    "ftx-cite",
                    IconName::AtSign,
                    i18n::text(lang, "inspector.cite_in_chat"),
                    p,
                    cx.listener(move |this, _, window, cx| {
                        let token = format!("@{rel_cite} ");
                        let cur = this.composer_input.read(cx).value().to_string();
                        if !cur.contains(token.trim()) {
                            let insert_text = if cur.is_empty() || cur.ends_with(char::is_whitespace) {
                                token
                            } else {
                                format!(" {token}")
                            };
                            this.composer_input.update(cx, |ta, cx| {
                                ta.insert(&insert_text, window, cx);
                                ta.focus(window, cx);
                            });
                        }
                        this.state.cite_file_in_composer(&rel_cite);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
    }

    /// Context menu for Right Sidebar tabs (right-click any tab or click top-bar `⋯`, `#6`).
    pub(in crate::ui) fn overlay_right_tab_menu(&self, tab_id: String, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let lang = self.state.language;
        let copied_msg = i18n::text(lang, "toast.copied");
        let total = self.state.right_tabs.len();
        let tab_idx = self.state.right_tabs.iter().position(|t| t.id == tab_id);
        let has_others = total > 1;
        let has_right = tab_idx.is_some_and(|i| i + 1 < total);
        let browser_url = self.state.right_tabs.iter().find(|t| t.id == tab_id).and_then(|t| match &t.kind {
            crate::state::RightTabKind::Browser { url, .. } if !url.trim().is_empty() && url != "about:blank" => Some(url.clone()),
            _ => None,
        });

        let tid_close = tab_id.clone();
        let tid_others = tab_id.clone();
        let tid_right = tab_id;

        self.popover_card(214., p)
            .child(self.menu_item_icon(
                "rtm-new",
                IconName::Plus,
                i18n::pick(lang, "新建标签页", "New Tab"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.state.new_right_tab_home();
                    this.right_search_input.update(cx, |i, cx| {
                        i.set_value("", window, cx);
                        i.focus(window, cx);
                    });
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when_some(browser_url, |el, url| {
                el.child(self.menu_item_icon(
                    "rtm-copy-url",
                    IconName::Copy,
                    i18n::pick(lang, "复制页面链接", "Copy Page URL"),
                    p,
                    cx.listener(move |this, _, _, cx| {
                        this.copy_to_clipboard(url.clone(), copied_msg, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_icon(
                "rtm-close",
                IconName::X,
                i18n::pick(lang, "关闭标签页", "Close Tab"),
                p,
                cx.listener(move |this, _, window, cx| {
                    let _ = this.state.close_right_tab(&tid_close);
                    this.sync_browser_url_input_from_state(window, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
            .when(has_others, |el| {
                el.child(self.menu_item_icon(
                    "rtm-close-others",
                    IconName::Minus,
                    i18n::pick(lang, "关闭其他标签页", "Close Other Tabs"),
                    p,
                    cx.listener(move |this, _, window, cx| {
                        this.state.close_other_right_tabs(&tid_others);
                        this.sync_browser_url_input_from_state(window, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .when(has_right, |el| {
                el.child(self.menu_item_icon(
                    "rtm-close-right",
                    IconName::ArrowRight,
                    i18n::pick(lang, "关闭右侧标签页", "Close Tabs to Right"),
                    p,
                    cx.listener(move |this, _, window, cx| {
                        this.state.close_right_tabs_to_right(&tid_right);
                        this.sync_browser_url_input_from_state(window, cx);
                        this.active_overlay = ActiveOverlay::None;
                        cx.notify();
                    }),
                ))
            })
            .child(div().my_0p5().h(px(1.)).bg(rgb(p.border)))
            .child(self.menu_item_danger_icon(
                "rtm-close-all",
                IconName::Trash,
                i18n::pick(lang, "关闭全部标签页", "Close All Tabs"),
                p,
                cx.listener(|this, _, window, cx| {
                    this.state.close_all_right_tabs();
                    this.sync_browser_url_input_from_state(window, cx);
                    this.active_overlay = ActiveOverlay::None;
                    cx.notify();
                }),
            ))
    }
}

/// Reveals a local file or directory in the user's native OS file manager (`#13`, right-click menu on Right Sidebar Files).
/// Runs on a lightweight background thread so D-Bus/file manager calls never block the GPUI UI thread or leave zombies (`P1-9`).
fn reveal_in_system_file_manager(full_path: &str, is_dir: bool)
{
    let owned_path = full_path.to_owned();
    let _ = std::thread::Builder::new().name("akmux-reveal-file".into()).spawn(move || {
        #[cfg(not(target_os = "windows"))]
        let p = std::path::Path::new(&owned_path);
        #[cfg(target_os = "macos")]
        {
            let mut cmd = std::process::Command::new("open");
            if !is_dir {
                cmd.arg("-R");
            }
            cmd.arg("--").arg(p);
            let _ = cmd.status();
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let win_path = owned_path.replace('/', "\\");
            let mut cmd = std::process::Command::new("explorer.exe");
            if is_dir {
                cmd.arg(&win_path);
            } else {
                // Use raw_arg so `/select,"<path with spaces>"` is parsed properly by Explorer.
                let escaped = win_path.replace('"', "");
                cmd.raw_arg(format!("/select,\"{escaped}\""));
            }
            let _ = cmd.status();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let uri_opt = url::Url::from_file_path(p).ok().map(|u| u.to_string()).filter(|u| !u.contains(','));
            let dbus_ok = !is_dir
                && uri_opt.as_deref().is_some_and(|uri| {
                    std::process::Command::new("dbus-send")
                        .args([
                            "--session",
                            "--dest=org.freedesktop.FileManager1",
                            "--type=method_call",
                            "/org/freedesktop/FileManager1",
                            "org.freedesktop.FileManager1.ShowItems",
                            &format!("array:string:{uri}"),
                            "string:",
                        ])
                        .status()
                        .is_ok_and(|s| s.success())
                });
            if !dbus_ok {
                let open_dir = if is_dir { p } else { p.parent().unwrap_or(p) };
                let _ = std::process::Command::new("xdg-open").arg("--").arg(open_dir).status();
            }
        }
    });
}

/// Converts a Linux path inside a WSL2 distribution into a Windows Explorer UNC path
/// (`\\wsl.localhost\<distro>\...`) so Windows Desktop can reveal WSL files natively.
pub(crate) fn wsl_unc_path_for_windows(distro: &str, host_path: &str) -> Option<String>
{
    let clean_distro = distro.trim();
    if clean_distro.is_empty() || clean_distro.contains(['/', '\\', '\0']) || clean_distro.chars().any(char::is_control) || clean_distro == "." || clean_distro == ".." {
        return None;
    }
    let trimmed = host_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with(r"\\") || (trimmed.as_bytes().get(1) == Some(&b':') && trimmed.as_bytes()[0].is_ascii_alphabetic()) {
        return Some(trimmed.replace('/', "\\"));
    }
    let normalized = trimmed.replace('\\', "/");
    let rel = normalized.trim_start_matches('/').replace('/', "\\");
    if rel.is_empty() {
        Some(format!(r"\\wsl.localhost\{clean_distro}"))
    } else {
        Some(format!(r"\\wsl.localhost\{clean_distro}\{rel}"))
    }
}

/// Resolves the local OS file-manager path for a file on `host` (supporting Local hosts on all OSes
/// and WSL hosts on Windows via `\\wsl.localhost\<distro>\...`).
pub(crate) fn resolve_file_manager_path_for_host(host: &HostInfo, full_path: &str, is_windows_client: bool) -> Option<String>
{
    if full_path.trim().is_empty() {
        return None;
    }
    match host.kind {
        HostKind::Local => Some(full_path.to_owned()),
        HostKind::Wsl if is_windows_client => {
            let distro = host.distribution.as_deref().or_else(|| host.host_id.strip_prefix("wsl:"))?;
            wsl_unc_path_for_windows(distro, full_path)
        }
        HostKind::Wsl | HostKind::Remote => None,
    }
}

fn join_host_path(cwd: &str, rel_path: &str) -> String
{
    if cwd.is_empty() {
        return rel_path.to_owned();
    }
    let is_win = cwd.contains('\\') || (cwd.as_bytes().get(1) == Some(&b':') && cwd.as_bytes()[0].is_ascii_alphabetic());
    if is_win {
        let base = cwd.trim_end_matches(['/', '\\']);
        let rel = rel_path.trim_start_matches(['/', '\\']).replace('/', "\\");
        format!("{base}\\{rel}")
    } else {
        format!("{}/{}", cwd.trim_end_matches('/'), rel_path.trim_start_matches('/'))
    }
}

#[cfg(test)]
mod tests
{
    use akmux_protocol::{HostInfo, HostKind, HostStatus, TransportMode};

    use super::{resolve_file_manager_path_for_host, wsl_unc_path_for_windows};

    fn sample_host(host_id: &str, kind: HostKind, distro: Option<&str>) -> HostInfo
    {
        HostInfo {
            host_id: host_id.into(),
            display_name: "Host".into(),
            kind,
            status: HostStatus::Online,
            transport: TransportMode::WslBridge,
            os: "linux".into(),
            arch: "x86_64".into(),
            home_dir: "/home/dev".into(),
            general_root_dir: "/home/dev".into(),
            daemon_version: "3.0.14".into(),
            protocol_version: 2,
            distribution: distro.map(ToOwned::to_owned),
            latency_ms: None,
            status_reason: None,
            enabled_agents: Vec::new(),
            registered_agents: Vec::new(),
        }
    }

    #[test]
    fn converts_wsl_linux_paths_to_windows_unc_and_rejects_remote_hosts()
    {
        assert_eq!(
            wsl_unc_path_for_windows("NixOS", "/home/marcus/repos/akmux/README.md").as_deref(),
            Some(r"\\wsl.localhost\NixOS\home\marcus\repos\akmux\README.md")
        );
        assert_eq!(wsl_unc_path_for_windows("Ubuntu-24.04", "/").as_deref(), Some(r"\\wsl.localhost\Ubuntu-24.04"));
        assert!(wsl_unc_path_for_windows("../bad", "/etc/passwd").is_none());

        let wsl_host = sample_host("wsl:NixOS", HostKind::Wsl, Some("NixOS"));
        assert_eq!(
            resolve_file_manager_path_for_host(&wsl_host, "/home/marcus/app", true).as_deref(),
            Some(r"\\wsl.localhost\NixOS\home\marcus\app")
        );
        assert!(resolve_file_manager_path_for_host(&wsl_host, "/home/marcus/app", false).is_none());

        let remote_host = sample_host("ssh:prod", HostKind::Remote, None);
        assert!(resolve_file_manager_path_for_host(&remote_host, "/srv/app", true).is_none());
    }
}
