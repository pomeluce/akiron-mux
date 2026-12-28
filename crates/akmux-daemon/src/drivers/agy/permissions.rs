//! Real-time permission mode evaluation for Antigravity ACP — backed by shared `agents::shared::permissions` & `acp`.

pub use crate::agents::shared::acp::acp_mode_id_for_permission as agy_acp_mode_id;
pub use crate::agents::shared::permissions::{
    evaluate_live_permission as evaluate_agy_permission, is_safe_non_destructive_command, parse_permission_mode as parse_agy_permission_mode,
    resolve_pending_acp_approvals_for_mode as resolve_pending_agy_approvals_for_mode, LivePermissionDecision, PendingPermissionEntry as AgyPendingApproval,
};
