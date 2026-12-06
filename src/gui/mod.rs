//! GPUI desktop shell. The configuration engine lives in `akmux_core` so the
//! GUI remains a presentation layer over the same tested operations.

#[cfg(feature = "gui")]
pub mod app;
#[cfg(feature = "gui")]
pub mod catalog_editor;
#[cfg(feature = "gui")]
pub mod i18n;
#[cfg(feature = "gui")]
pub mod icons;
#[cfg(feature = "gui")]
pub mod theme;
