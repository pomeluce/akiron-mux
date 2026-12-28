//! Headless provider configuration engine for AkironMux v3.
//!
//! Manages Codex CLI (`codex`) and Antigravity CLI (`agy`) provider profiles,
//! credential stores (OS keyring, headless AES-256-GCM Host Vault, and transient
//! Client-Brokered Apply overlays), encrypted central backups, external-change
//! classification, and atomic apply/rollback transactions.
//!
//! Claude Code is intentionally removed in v3; legacy v2 `config.json` files
//! containing `claude_code` fields load silently without touching
//! `~/.claude/settings.json`.

pub mod adapters;
pub mod core;
pub mod targets;

pub use akmux_protocol::AgentKind;
pub use core::credentials::{CredentialError, CredentialStore, HostVaultCredentialStore, MemoryCredentialStore, OsCredentialStore, OverlayCredentialStore, SecretString};
pub use core::error::{Error, Result};
pub use core::model::{HostId, ProviderProfile, ToolId};
pub use core::service::AkmuxService;
