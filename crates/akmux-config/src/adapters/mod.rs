pub mod antigravity;
pub mod codex;
pub mod pi;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use crate::core::backup::BackupFileInput;
use crate::core::credentials::SecretString;
use crate::core::error::Result;
use crate::core::fingerprint::MISSING;
use crate::core::model::{Profile, Target, ToolId, ToolState};
use crate::targets::io::TargetIo;
use crate::targets::paths::PathPair;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupClassification
{
    OfficialAuth,
    ThirdPartyAuth,
    UnknownAuth,
    AntigravitySettings,
    CodexConfig,
    GeneratedCatalog,
    PiModels,
    PiSettings,
}

impl BackupClassification
{
    pub fn as_str(self) -> &'static str
    {
        match self {
            Self::OfficialAuth => "official_auth",
            Self::ThirdPartyAuth => "third_party_auth",
            Self::UnknownAuth => "unknown_auth",
            Self::AntigravitySettings => "antigravity_settings",
            Self::CodexConfig => "codex_config",
            Self::GeneratedCatalog => "generated_catalog",
            Self::PiModels => "pi_models",
            Self::PiSettings => "pi_settings",
        }
    }

    pub fn contains_secret(self) -> bool
    {
        matches!(self, Self::OfficialAuth | Self::ThirdPartyAuth | Self::UnknownAuth | Self::AntigravitySettings)
    }

    pub fn from_str_opt(value: Option<&str>) -> Option<Self>
    {
        match value {
            Some("official_auth") => Some(Self::OfficialAuth),
            Some("third_party_auth") => Some(Self::ThirdPartyAuth),
            Some("unknown_auth") => Some(Self::UnknownAuth),
            Some("antigravity_settings") => Some(Self::AntigravitySettings),
            Some("codex_config") => Some(Self::CodexConfig),
            Some("generated_catalog") => Some(Self::GeneratedCatalog),
            Some("pi_models") => Some(Self::PiModels),
            Some("pi_settings") => Some(Self::PiSettings),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthKind
{
    Missing,
    Official,
    AkmuxThirdParty,
    Unknown,
}

impl AuthKind
{
    pub fn classification(&self) -> Option<&'static str>
    {
        match self {
            Self::Missing => None,
            Self::Official => Some("official_auth"),
            Self::AkmuxThirdParty => Some("third_party_auth"),
            Self::Unknown => Some("unknown_auth"),
        }
    }

    pub fn label(&self) -> &'static str
    {
        match self {
            Self::Missing => "missing",
            Self::Official => "official",
            Self::AkmuxThirdParty => "third_party",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthState
{
    pub kind: AuthKind,
    #[serde(default)]
    pub present: bool,
}

#[derive(Clone)]
pub struct NativeFile
{
    pub logical_name: String,
    pub path: PathPair,
    pub contents: Option<Vec<u8>>,
}

impl fmt::Debug for NativeFile
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter
            .debug_struct("NativeFile")
            .field("logical_name", &self.logical_name)
            .field("path", &self.path)
            .field("contents_len", &self.contents.as_ref().map(Vec::len))
            .finish()
    }
}

#[derive(Clone, Debug, Default)]
pub struct NativeState
{
    pub files: BTreeMap<String, NativeFile>,
    pub official_auth_present: bool,
}

impl NativeState
{
    pub fn file(&self, logical_name: &str) -> Option<&NativeFile>
    {
        self.files.get(logical_name)
    }

    pub fn contents(&self, logical_name: &str) -> Option<&[u8]>
    {
        self.file(logical_name).and_then(|file| file.contents.as_deref())
    }

    pub fn fingerprint(&self, logical_name: &str) -> String
    {
        crate::core::fingerprint::fingerprint(self.contents(logical_name))
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExternalState
{
    pub managed: BTreeMap<String, Value>,
    pub secret_presence: BTreeMap<String, bool>,
    pub secret_digests: BTreeMap<String, String>,
    pub fingerprints: BTreeMap<String, String>,
    pub parse_errors: BTreeMap<String, String>,
    pub auth: Option<AuthState>,
    pub warnings: Vec<String>,
}

impl ExternalState
{
    pub fn value(&self, key: &str) -> Value
    {
        self.managed.get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn has_parse_error(&self) -> bool
    {
        !self.parse_errors.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct PlannedWrite
{
    pub logical_name: String,
    pub path: PathPair,
    pub contents: FileContents,
    pub private: bool,
    pub classification: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PlannedRemoval
{
    pub logical_name: String,
    pub path: PathPair,
    pub classification: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ExpectedState
{
    pub managed: BTreeMap<String, Value>,
    pub secret_presence: BTreeMap<String, bool>,
    pub secret_digests: BTreeMap<String, String>,
    pub file_fingerprints: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default)]
pub struct ApplyPlan
{
    pub writes: Vec<PlannedWrite>,
    pub removals: Vec<PlannedRemoval>,
    pub backups: Vec<BackupFileInput>,
    pub expected: ExpectedState,
    pub generated_files: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Default)]
pub struct FileContents(pub Vec<u8>);

impl fmt::Debug for FileContents
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result
    {
        formatter.debug_struct("FileContents").field("bytes", &self.0.len()).finish()
    }
}

pub struct PlanContext<'a>
{
    pub target: &'a Target,
    pub paths: &'a crate::targets::paths::TargetPaths,
    pub tool_state: &'a ToolState,
    pub native: &'a NativeState,
    pub external: &'a ExternalState,
    pub secret: Option<SecretString>,
    pub official_auth_restore: Option<Vec<u8>>,
}

pub trait ToolAdapter: Send + Sync
{
    fn tool(&self) -> ToolId;

    fn read_native_state(&self, target: &Target, paths: &crate::targets::paths::TargetPaths, io: &dyn TargetIo) -> Result<NativeState>;

    fn parse_external_state(&self, target: &Target, paths: &crate::targets::paths::TargetPaths, native: &NativeState) -> Result<ExternalState>;

    fn plan(&self, context: &PlanContext<'_>, profile: &Profile) -> Result<ApplyPlan>;

    fn verify(&self, target: &Target, paths: &crate::targets::paths::TargetPaths, native: &NativeState, expected: &ExpectedState) -> Result<VerificationResult>;
}

#[derive(Clone, Debug, Default)]
pub struct VerificationResult
{
    pub mismatches: Vec<String>,
}

impl VerificationResult
{
    pub fn ok(&self) -> bool
    {
        self.mismatches.is_empty()
    }
}

pub fn adapter(tool: ToolId) -> &'static dyn ToolAdapter
{
    match tool {
        ToolId::Antigravity => &antigravity::ANTIGRAVITY_ADAPTER,
        ToolId::Codex => &codex::CODEX_ADAPTER,
        ToolId::Pi => &pi::PI_ADAPTER,
    }
}

pub fn read_file(io: &dyn TargetIo, logical_name: &str, path: &PathPair) -> Result<NativeFile>
{
    let contents = io.read(&path.host)?;
    Ok(NativeFile {
        logical_name: logical_name.to_owned(),
        path: path.clone(),
        contents,
    })
}

pub fn backup_input(native: &NativeState, logical_name: &str, classification: Option<&str>) -> Option<BackupFileInput>
{
    let file = native.file(logical_name)?;
    let contents = file.contents.clone()?;
    let contains_secret = BackupClassification::from_str_opt(classification).is_some_and(BackupClassification::contains_secret);
    Some(BackupFileInput {
        logical_name: logical_name.to_owned(),
        original_native_path: file.path.native.clone(),
        contents,
        contains_secret,
        classification: classification.map(ToOwned::to_owned),
    })
}

pub fn fingerprint_for(contents: &[u8]) -> String
{
    crate::core::fingerprint::sha256_hex(contents)
}

pub fn missing_fingerprint() -> String
{
    MISSING.to_owned()
}

pub fn parse_json_object(path: &Path, contents: &[u8]) -> Result<Map<String, Value>>
{
    let value: Value = serde_json::from_slice(contents).map_err(|error| crate::core::error::Error::parse(path, error.to_string()))?;
    match value {
        Value::Object(object) => Ok(object),
        _ => Err(crate::core::error::Error::parse(path, "root must be a JSON object")),
    }
}

pub fn serialize_json(object: &Map<String, Value>) -> Result<Vec<u8>>
{
    let mut bytes = serde_json::to_vec_pretty(object).map_err(|error| crate::core::error::Error::Other(format!("could not serialize JSON: {error}")))?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub fn verify_common(external: &ExternalState, expected: &ExpectedState) -> VerificationResult
{
    let mut mismatches = Vec::new();
    for (key, expected_value) in &expected.managed {
        let actual = external.managed.get(key).cloned().unwrap_or(Value::Null);
        if &actual != expected_value {
            mismatches.push(format!("{key} expected {}, found {}", display_value(expected_value), display_value(&actual)));
        }
    }
    for (key, expected_present) in &expected.secret_presence {
        let actual = external.secret_presence.get(key).copied().unwrap_or(false);
        if actual != *expected_present {
            mismatches.push(format!("{key} expected {}", if *expected_present { "present" } else { "absent" }));
        }
    }
    for (key, expected_digest) in &expected.secret_digests {
        let actual = external.secret_digests.get(key).cloned().unwrap_or_else(missing_fingerprint);
        if &actual != expected_digest {
            mismatches.push(format!("{key} value does not match the applied secret"));
        }
    }
    for (logical, expected_fingerprint) in &expected.file_fingerprints {
        let actual = external.fingerprints.get(logical).cloned().unwrap_or_else(missing_fingerprint);
        if &actual != expected_fingerprint {
            mismatches.push(format!(
                "{logical} file fingerprint changed (expected {}, found {})",
                short_fingerprint(expected_fingerprint),
                short_fingerprint(&actual)
            ));
        }
    }
    if !external.parse_errors.is_empty() {
        for (file, error) in &external.parse_errors {
            mismatches.push(format!("{file} could not be parsed: {error}"));
        }
    }
    VerificationResult { mismatches }
}

fn display_value(value: &Value) -> String
{
    match value {
        Value::Null => "absent".to_owned(),
        Value::String(value) => format!("\"{value}\""),
        other => other.to_string(),
    }
}

fn short_fingerprint(value: &str) -> String
{
    if value == MISSING || value.len() <= 12 {
        value.to_owned()
    } else {
        format!("{}…", &value[..12])
    }
}

pub fn required_secret(context: &PlanContext<'_>, profile_id: &str) -> Result<SecretString>
{
    context.secret.clone().ok_or_else(|| crate::core::error::Error::MissingCredential(profile_id.to_owned()))
}
