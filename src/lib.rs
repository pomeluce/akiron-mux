//! Core configuration engine for AkironMux.
//!
//! The GUI crate is intentionally thin: every operation that reads or writes a
//! native CLI configuration lives in this library so it can be tested without
//! opening a window.

extern crate self as akmux_core;

pub mod adapters;
pub mod core;
pub mod gui;
pub mod targets;

pub use core::error::{Error, Result};
