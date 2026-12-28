//! Vertical Agent Adapter architecture & Host `AgentRegistry` (`ADR-0001`).

pub mod antigravity;
pub mod codex;
pub mod pi;
pub mod registry;
pub mod shared;
pub mod traits;

pub use registry::AgentRegistry;
pub use traits::{AgentAdapter, AgentCatalogCapability, AgentGlobalModelCapability, AgentHistoryCapability, AgentSessionLockCapability};
