use serde_json::Value;
use std::collections::BTreeMap;
use toml_edit::{DocumentMut, Item};
use url::Url;

use crate::adapters::{AuthKind, ExternalState, NativeState};
use crate::core::catalog::CodexCatalog;
use crate::core::credentials::SecretString;
use crate::core::error::{Error, Result};
use crate::core::model::{AntigravityProfile, CodexProfile, PiModel, PiProfile, ProfileMode, Target, ToolId, WireProtocol, MANAGED_CODEX_PROVIDER_ID, OFFICIAL_CODEX_BASE_URL};
use crate::targets::paths::TargetPaths;

#[derive(Clone, Debug)]
pub struct ImportPreview
{
    pub tool: ToolId,
    pub mode: ProfileMode,
    pub suggested_name: String,
    pub antigravity: Option<AntigravityProfile>,
    pub codex: Option<CodexProfile>,
    pub pi: Option<PiProfile>,
    pub has_secret: bool,
    pub source_files: Vec<String>,
    pub fields: BTreeMap<String, String>,
    pub warnings: Vec<String>,
}

impl ImportPreview
{
    pub fn summary(&self) -> String
    {
        match self.tool {
            ToolId::Antigravity => self
                .antigravity
                .as_ref()
                .map(|settings| format!("{} ({})", settings.url, wire_protocol_name(settings.wire_protocol)))
                .unwrap_or_else(|| "official Google login".to_owned()),
            ToolId::Codex => self
                .codex
                .as_ref()
                .map(|settings| settings.base_url.clone())
                .unwrap_or_else(|| OFFICIAL_CODEX_BASE_URL.to_owned()),
            ToolId::Pi => self
                .pi
                .as_ref()
                .map(|settings| format!("{} ({})", settings.base_url, settings.api))
                .unwrap_or_else(|| "official Pi auth".to_owned()),
        }
    }
}

pub fn preview(target: &Target, tool: ToolId, native: &NativeState, external: &ExternalState) -> Result<ImportPreview>
{
    if external.has_parse_error() {
        let (file, reason) = external
            .parse_errors
            .iter()
            .next()
            .map(|(file, reason)| (file.clone(), reason.clone()))
            .unwrap_or_else(|| ("settings".to_owned(), "unknown parse error".to_owned()));
        let path = native.file(&file).map(|native_file| native_file.path.host.clone()).unwrap_or_default();
        return Err(Error::CorruptNativeFile { path, reason });
    }
    match tool {
        ToolId::Antigravity => preview_antigravity(target, native, external),
        ToolId::Codex => preview_codex(target, native, external),
        ToolId::Pi => preview_pi(native, external),
    }
}

fn preview_antigravity(target: &Target, native: &NativeState, external: &ExternalState) -> Result<ImportPreview>
{
    let mut warnings = Vec::new();
    let mut source_files = Vec::new();
    let mut fields = BTreeMap::new();
    if let Some(file) = native.file("settings") {
        if file.contents.is_some() {
            source_files.push(file.path.native.clone());
        }
    }
    let gateway = native
        .contents("settings")
        .and_then(|contents| serde_json::from_slice::<Value>(contents).ok())
        .and_then(|value| value.get("gateway").and_then(Value::as_object).cloned());
    let url = gateway
        .as_ref()
        .and_then(|gateway| gateway.get("url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let enabled = gateway.as_ref().and_then(|gateway| gateway.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
    let raw_secret_present = external.secret_presence.get("gateway.apiKey").copied().unwrap_or(false);
    let wire_protocol = match gateway.as_ref().and_then(|gateway| gateway.get("wireProtocol")).and_then(Value::as_str) {
        Some("openai") => WireProtocol::Openai,
        _ => WireProtocol::Genai,
    };
    if let Some(url) = &url {
        fields.insert("base_url".to_owned(), url.clone());
    }
    fields.insert("wire_protocol".to_owned(), wire_protocol_name(wire_protocol).to_owned());
    fields.insert("api_key".to_owned(), if raw_secret_present { "present" } else { "absent" }.to_owned());

    let mode = if enabled && url.is_some() { ProfileMode::ThirdParty } else { ProfileMode::Official };
    let has_secret = mode == ProfileMode::ThirdParty && raw_secret_present;
    let settings = if mode == ProfileMode::ThirdParty {
        url.as_ref().map(|url| AntigravityProfile {
            url: url.clone(),
            wire_protocol,
            extra: Default::default(),
        })
    } else {
        None
    };
    if target.is_windows_native() && mode == ProfileMode::ThirdParty {
        warnings.push("The Windows-native agy CLI may not support this gateway.".to_owned());
    }
    if !has_secret && mode == ProfileMode::ThirdParty {
        warnings.push("No gateway API key was found in the native settings.".to_owned());
    }
    Ok(ImportPreview {
        tool: ToolId::Antigravity,
        mode,
        suggested_name: suggested_name(mode, "Antigravity", url.as_deref()),
        antigravity: settings,
        codex: None,
        pi: None,
        has_secret,
        source_files,
        fields,
        warnings,
    })
}

fn preview_codex(target: &Target, native: &NativeState, external: &ExternalState) -> Result<ImportPreview>
{
    let mut warnings = Vec::new();
    let mut source_files = Vec::new();
    for file in ["config", "auth", "catalog"] {
        if let Some(native_file) = native.file(file) {
            if native_file.contents.is_some() {
                source_files.push(native_file.path.native.clone());
            }
        }
    }
    let document: Option<DocumentMut> = native
        .contents("config")
        .and_then(|contents| std::str::from_utf8(contents).ok())
        .and_then(|text| text.parse().ok());
    let provider_id = document
        .as_ref()
        .and_then(|document| document.get("model_provider"))
        .and_then(Item::as_str)
        .unwrap_or(MANAGED_CODEX_PROVIDER_ID);
    let base_url = document
        .as_ref()
        .and_then(|document| document.get("model_providers"))
        .and_then(Item::as_table)
        .and_then(|providers| providers.get(provider_id))
        .and_then(Item::as_table)
        .and_then(|provider| provider.get("base_url"))
        .and_then(Item::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    let default_slug = document.as_ref().and_then(|doc| doc.get("model")).and_then(Item::as_str);
    let catalog = native.contents("catalog").and_then(|contents| CodexCatalog::from_codex_json(contents, default_slug).ok());
    if catalog.is_none() && document.as_ref().and_then(|document| document.get("model_catalog_json")).and_then(Item::as_str).is_some() {
        warnings.push("A model_catalog_json reference exists, but the generated Catalog file could not be imported.".to_owned());
    }
    let auth_kind = external.auth.as_ref().map(|auth| auth.kind).unwrap_or(AuthKind::Missing);
    let official = base_url.as_deref() == Some(OFFICIAL_CODEX_BASE_URL) || base_url.is_none();
    let mode = if official { ProfileMode::Official } else { ProfileMode::ThirdParty };
    let has_secret = mode == ProfileMode::ThirdParty && extract_secret(ToolId::Codex, native)?.is_some();
    let mut fields = BTreeMap::new();
    if let Some(url) = &base_url {
        fields.insert("base_url".to_owned(), url.clone());
    }
    fields.insert("auth".to_owned(), auth_kind.label().to_owned());
    if catalog.is_some() {
        fields.insert("catalog".to_owned(), "present".to_owned());
    }
    if mode == ProfileMode::ThirdParty && !has_secret {
        warnings.push("No third-party API key was found in auth.json.".to_owned());
    }
    if auth_kind == AuthKind::Unknown {
        warnings.push("auth.json is not a recognized Codex credential format.".to_owned());
    }
    if target.kind == crate::core::model::TargetKind::Wsl {
        warnings.push("WSL paths are imported from the selected distribution.".to_owned());
    }
    Ok(ImportPreview {
        tool: ToolId::Codex,
        mode,
        suggested_name: suggested_name(mode, "Codex", base_url.as_deref()),
        antigravity: None,
        codex: if mode == ProfileMode::ThirdParty {
            Some(CodexProfile {
                base_url: base_url.unwrap_or_else(|| OFFICIAL_CODEX_BASE_URL.to_owned()),
                catalog,
                extra: Default::default(),
            })
        } else {
            None
        },
        pi: None,
        has_secret,
        source_files,
        fields,
        warnings,
    })
}

pub fn extract_secret(tool: ToolId, native: &NativeState) -> Result<Option<SecretString>>
{
    match tool {
        ToolId::Antigravity => {
            let Some(contents) = native.contents("settings") else {
                return Ok(None);
            };
            let value: Value = serde_json::from_slice(contents).map_err(|error| Error::parse("settings", error.to_string()))?;
            let secret = value
                .get("gateway")
                .and_then(Value::as_object)
                .and_then(|gateway| gateway.get("apiKey"))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(SecretString::new);
            Ok(secret)
        }
        ToolId::Codex => {
            let Some(contents) = native.contents("auth") else {
                return Ok(None);
            };
            let value: Value = serde_json::from_slice(contents).map_err(|error| Error::parse("auth", error.to_string()))?;
            let secret = value
                .as_object()
                .and_then(|object| object.get("OPENAI_API_KEY").or_else(|| object.get("openai_api_key")))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(SecretString::new);
            Ok(secret)
        }
        ToolId::Pi => {
            let Some(contents) = native.contents("auth") else {
                return Ok(None);
            };
            let default_provider = native
                .contents("settings")
                .and_then(|b| serde_json::from_slice::<Value>(b).ok())
                .and_then(|v| v.get("defaultProvider").and_then(Value::as_str).map(ToOwned::to_owned));
            let value: Value = serde_json::from_slice(contents).map_err(|error| Error::parse("auth", error.to_string()))?;
            let secret = value
                .as_object()
                .and_then(|obj| {
                    default_provider
                        .as_deref()
                        .and_then(|pid| obj.get(pid))
                        .or_else(|| obj.get(crate::adapters::pi::MANAGED_PI_PROVIDER_ID))
                        .or_else(|| obj.values().next())
                        .and_then(|entry| entry.get("key").and_then(Value::as_str).or_else(|| entry.as_str()))
                })
                .filter(|s| !s.is_empty())
                .map(SecretString::new);
            Ok(secret)
        }
    }
}

fn preview_pi(native: &NativeState, external: &ExternalState) -> Result<ImportPreview>
{
    let mut source_files = Vec::new();
    for file in ["models", "auth", "settings"] {
        if let Some(native_file) = native.file(file) {
            if native_file.contents.is_some() {
                source_files.push(native_file.path.native.clone());
            }
        }
    }
    let models_json: Option<Value> = native.contents("models").and_then(|b| serde_json::from_slice(b).ok());
    let settings_json: Option<Value> = native.contents("settings").and_then(|b| serde_json::from_slice(b).ok());
    let default_provider = settings_json.as_ref().and_then(|s| s.get("defaultProvider")).and_then(Value::as_str).map(ToOwned::to_owned);
    let providers = models_json.as_ref().and_then(|m| m.get("providers")).and_then(Value::as_object);
    let (provider_id, prov_obj) = default_provider
        .as_deref()
        .and_then(|pid| providers.and_then(|map| map.get(pid).and_then(Value::as_object).map(|o| (pid.to_owned(), o))))
        .or_else(|| providers.and_then(|map| map.iter().find_map(|(k, v)| v.as_object().map(|o| (k.clone(), o)))))
        .map(|(k, o)| (Some(k), Some(o)))
        .unwrap_or((None, None));

    let base_url = prov_obj.and_then(|o| o.get("baseUrl")).and_then(Value::as_str).map(ToOwned::to_owned);
    let api = prov_obj.and_then(|o| o.get("api")).and_then(Value::as_str).unwrap_or("openai-responses").to_owned();
    let models: Vec<PiModel> = prov_obj
        .and_then(|o| o.get("models"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let id = m.get("id")?.as_str()?.to_owned();
                    Some(PiModel {
                        id,
                        name: m.get("name").and_then(Value::as_str).map(ToOwned::to_owned),
                        api: m.get("api").and_then(Value::as_str).map(ToOwned::to_owned),
                        reasoning: m.get("reasoning").and_then(Value::as_bool).unwrap_or(false),
                        context_window: m.get("contextWindow").and_then(Value::as_u64),
                        max_tokens: m.get("maxTokens").and_then(Value::as_u64),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mode = if base_url.is_some() { ProfileMode::ThirdParty } else { ProfileMode::Official };
    let has_secret = mode == ProfileMode::ThirdParty && external.secret_presence.get("auth.apiKey").copied().unwrap_or(false);
    let mut fields = BTreeMap::new();
    if let Some(pid) = &provider_id {
        fields.insert("provider_id".into(), pid.clone());
    }
    if let Some(url) = &base_url {
        fields.insert("base_url".into(), url.clone());
    }
    fields.insert("api".into(), api.clone());

    Ok(ImportPreview {
        tool: ToolId::Pi,
        mode,
        suggested_name: suggested_name(mode, "Pi", base_url.as_deref()),
        antigravity: None,
        codex: None,
        pi: if mode == ProfileMode::ThirdParty {
            Some(PiProfile {
                provider_id: provider_id.unwrap_or_else(|| crate::adapters::pi::MANAGED_PI_PROVIDER_ID.to_owned()),
                base_url: base_url.unwrap_or_default(),
                api,
                models,
                extra: Default::default(),
            })
        } else {
            None
        },
        has_secret,
        source_files,
        fields,
        warnings: Vec::new(),
    })
}

fn suggested_name(mode: ProfileMode, tool: &str, url: Option<&str>) -> String
{
    match mode {
        ProfileMode::Official => format!("{tool} Official"),
        ProfileMode::ThirdParty => {
            let host = url
                .and_then(|url| Url::parse(url).ok())
                .and_then(|url| url.host_str().map(ToOwned::to_owned))
                .unwrap_or_else(|| "Third Party".to_owned());
            format!("{tool} {host}")
        }
    }
}

fn wire_protocol_name(protocol: WireProtocol) -> &'static str
{
    match protocol {
        WireProtocol::Genai => "genai",
        WireProtocol::Openai => "openai",
    }
}

/// The preview needs the same paths the adapter read, only for UI display.
pub fn source_paths(target: &Target, tool: ToolId) -> Vec<String>
{
    let paths = TargetPaths::new(target);
    paths.for_tool(tool).into_iter().map(|path| path.native).collect()
}
