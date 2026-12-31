//! GPUI Codex / ChatGPT minimal neutral desktop shell (`akmux-desktop` v3.1).
//!
//! Modular layout (`D1`–`D16`):
//! - `icons`: official Codex / Antigravity / Pi brand icons
//! - `sidebar`: collapsible left sidebar with grouped Discovered native history & localized Local host
//! - `timeline`: auto-scrolling conversation timeline, left-edge ChatGPT minimap, & floating composer
//! - `inspector`: drag-resizable ChatGPT Right Sidebar (Browser, Terminal, Files, Changes, Side Chat)
//! - `overlays`: upward-anchored composer pickers, 2-level Agent×Model menu, thread header dropdown, modals
//! - `settings`: full-window 10-section bilingual ChatGPT Settings Center
//! - `automations`: Scheduled Tasks & Automations Inbox

mod automations;
mod host_dispatch;
pub(super) mod icons;
mod init;
mod init_runtime;
mod inspector;
mod markdown;
mod mermaid_card;
mod mermaid_lightbox;
mod modal_submit;
mod navigation;
mod overlay_types;
mod overlays;
mod render;
mod runner;
mod settings;
mod shortcuts;
mod sidebar;
mod subdomains;
mod sync;
mod timeline;
mod types;
pub(super) mod window_chrome;

pub use runner::{run_desktop, run_desktop_with_instance};
pub(super) use types::SavedThreadScroll;
pub use types::*;
