//! AkironMux v3 Host Daemon (`akmuxd`).
//!
//! Runs natively on Local Hosts, inside WSL2 distributions (WSL Hosts), and on
//! Remote Hosts, owning SQLite WAL metadata, multi-Agent drivers (Codex,
//! Antigravity, Pi), Native History indexing, Attachment staging, Provider config
//! RPCs, Git Worktrees & Diff, Host Chromium + CDP Browser & Browser MCP,
//! Read-Only Workspace Inspection MCP, and Enhanced Scheduler.

pub mod agents;
pub mod archive;
pub mod attachments;
pub mod browser;
pub(crate) mod browser_runtime;
pub mod catalog;
pub mod drivers;
pub mod e2ee;
pub mod engine;
pub mod files;
pub mod history;
pub mod marketplace;
pub mod mcp;
pub(crate) mod process_util;
pub mod providers;
pub mod remote;
pub mod scheduler;
pub mod session_lock;
pub mod skills;
pub mod storage;
pub mod terminal;
pub mod transport;
pub mod tray;
pub mod turn_undo;
pub mod worktree;

pub fn daemon_version() -> &'static str
{
    env!("CARGO_PKG_VERSION")
}
