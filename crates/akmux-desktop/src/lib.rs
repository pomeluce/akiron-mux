//! AkironMux v3 GPUI Desktop Client (`akmux`).
//!
//! Architectural invariant: `akmux-desktop` depends ONLY on `akmux-protocol`
//! (plus `gpui-kit` when the `gui` feature is enabled), never directly on
//! `akmux-config` or `akmux-daemon`.

pub mod browser_viewport;
pub mod client;
pub mod composer_triggers;
pub mod i18n;
pub mod markdown_links;
pub mod mermaid;
pub mod preferences;
pub mod single_instance;
pub mod state;
pub mod streaming_reveal;
pub mod terminal;
pub mod theme;
pub mod timeline_model;
#[cfg(feature = "gui")]
pub mod tray;
#[cfg(feature = "gui")]
pub mod ui;

pub fn desktop_version() -> &'static str
{
    env!("CARGO_PKG_VERSION")
}
