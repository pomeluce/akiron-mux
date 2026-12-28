use crate::adapters::AuthState;
use crate::core::apply::ApplyOutcome;
use crate::core::error::Error;
use crate::core::model::{AppliedState, Profile, SyncState, ToolDetection, ToolId};

#[derive(Clone, Debug)]
pub struct ToolStatus
{
    pub tool: ToolId,
    pub detection: Option<ToolDetection>,
    pub active_profile: Option<Profile>,
    pub applied: Option<AppliedState>,
    pub sync: SyncState,
    pub auth: Option<AuthState>,
    pub warnings: Vec<String>,
    pub config_paths: Vec<String>,
    pub credential_available: Option<bool>,
}

#[derive(Debug)]
pub struct ToolApplyResult
{
    pub tool: ToolId,
    pub result: std::result::Result<ApplyOutcome, Error>,
}

#[derive(Clone, Debug)]
pub struct RestoreOutcome
{
    pub backup_id: String,
    pub new_backup_id: Option<String>,
    pub files_restored: Vec<String>,
    pub warnings: Vec<String>,
}

/// A secret-free description of what an apply would change.
#[derive(Clone, Debug)]
pub struct ApplyPreview
{
    pub tool: ToolId,
    pub profile_id: String,
    pub files: Vec<PreviewFile>,
    pub managed_changes: Vec<PreviewChange>,
    pub secret_changes: Vec<PreviewSecretChange>,
    pub warnings: Vec<String>,
    pub sync: SyncState,
}

#[derive(Clone, Debug)]
pub struct PreviewFile
{
    pub logical_name: String,
    pub native_path: String,
    pub action: &'static str,
}

#[derive(Clone, Debug)]
pub struct PreviewChange
{
    pub field: String,
    pub current: String,
    pub desired: String,
}

#[derive(Clone, Debug)]
pub struct PreviewSecretChange
{
    pub field: String,
    pub current_present: bool,
    pub desired_present: bool,
}
