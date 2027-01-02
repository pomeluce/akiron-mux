//! Right Sidebar → Files tab strictly matching ChatGPT Desktop (`2d`, `#13`, `#18`, `#19`):
//! - Left pane (`flex-1`): File Content Viewer with configured Nerd/Code font + `syntect` 200+ language highlighting (incl. Nix)
//! - Center: 5px drag-to-resize splitter sash (`150px–460px`, persisted)
//! - Right pane: File Search Box + true IDE-style expandable recursive File Tree (chevrons + depth indentation + Git badges)

mod doc_viewer;
mod local_preview_server;
mod office_primitives;
pub(in crate::ui) mod page_viewer;
pub(in crate::ui) mod preview;
mod scrollbar;
mod sheet_viewer;
mod slide_viewer;
mod table_viewer;
mod tree;
mod word_viewer;

use gpui_kit::*;

use crate::theme::NeutralPalette;
use crate::ui::AkironMuxApp;

impl AkironMuxApp
{
    pub(in crate::ui) fn render_files_inspector(&self, p: NeutralPalette, cx: &mut Context<Self>) -> impl IntoElement
    {
        let viewer_pane = self.render_file_preview_pane(p, cx);
        let tree_pane = self.render_files_tree_pane(p, cx);

        // Draggable vertical splitter sash between Left Viewer and Right File Tree (`#18`)
        let splitter_sash = div()
            .id("files-tree-splitter")
            .w(px(5.))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .bg(if self.dragging_files_splitter { rgb(p.accent_bg) } else { rgb(p.border) })
            .hover(|s| s.bg(rgb(p.accent_bg)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    if ev.click_count >= 2 {
                        this.state.set_files_tree_width(240.0);
                        this.state.commit_files_tree_width();
                        this.dragging_files_splitter = false;
                    } else {
                        this.dragging_files_splitter = true;
                    }
                    cx.notify();
                }),
            );

        let bounds_slot = self.files_pane_bounds.clone();
        let bounds_tracker = canvas(
            move |bounds, _, _| {
                if let Ok(mut g) = bounds_slot.lock() {
                    *g = Some(bounds);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();

        // Strictly: Left = File Content Viewer, Splitter Sash, Right = Expandable File Tree + Search (`#18`)
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .child(bounds_tracker)
            .child(viewer_pane)
            .child(splitter_sash)
            .child(tree_pane)
    }
}

/// Opens a local file path using the OS default application (detached, non-blocking, shell-injection-safe `D6`).
pub(super) fn open_path_in_system_app(path: &str)
{
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb: Vec<u16> = OsStr::new("open").encode_wide().chain(std::iter::once(0)).collect();
        let file: Vec<u16> = OsStr::new(path).encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let mut c = std::process::Command::new("open");
            c.arg(path);
            c
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let mut cmd = {
            let mut c = std::process::Command::new("xdg-open");
            c.arg(path);
            c
        };
        let _ = cmd
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}
