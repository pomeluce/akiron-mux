//! Shared cross-process and cross-device protocol definitions for AkironMux v3.
//!
//! All clients (`akmux-desktop`, `mobile/`) and daemons (`akmux-daemon`,
//! `akmux-relay`) share this crate as the single source of truth for domain
//! types, canonical timeline items, provider RPCs, 3-channel framing,
//! `Noise_IK_25519_ChaChaPoly_SHA256` E2EE, encrypted Push envelopes, and
//! TypeScript code generation.

pub mod automation;
pub mod domain;
pub mod framing;
pub mod noise;
pub mod provider;
pub mod push;
pub mod rpc;
pub mod ts_export;
pub mod workspace;

pub use automation::*;
pub use domain::*;
pub use framing::*;
pub use noise::*;
pub use provider::*;
pub use push::*;
pub use rpc::*;
pub use workspace::*;
