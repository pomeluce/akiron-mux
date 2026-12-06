use serde_json::{Map, Value};
use std::collections::BTreeMap;
use toml_edit::{DocumentMut, Item, Table};

use crate::adapters::{
    backup_input, fingerprint_for, missing_fingerprint, read_file, required_secret, verify_common, ApplyPlan, AuthKind, AuthState, ExpectedState, ExternalState, NativeState,
    PlanContext, PlannedRemoval, PlannedWrite, ToolAdapter, VerificationResult,
};
use crate::core::catalog::CodexCatalog;
use crate::core::error::{Error, Result};
use crate::core::files;
use crate::core::model::{codex_provider_name, Profile, ProfileMode, Target, ToolId, MANAGED_CODEX_PROVIDER_ID, OFFICIAL_CODEX_BASE_URL};
use crate::core::redaction::redact_text;
use crate::targets::io::TargetIo;
use crate::targets::paths::TargetPaths;

pub static CODEX_ADAPTER: CodexAdapter = CodexAdapter;

const MANAGED_PROVIDER_KEYS: [&str; 4] = ["name", "base_url", "wire_api", "requires_openai_auth"];

pub struct CodexAdapter;

impl ToolAdapter for CodexAdapter
{
    fn tool(&self) -> ToolId
    {
        ToolId::Codex
    }

    fn read_native_state(&self, _target: &Target, paths: &TargetPaths, io: &dyn TargetIo) -> Result<NativeState>
    {
        let mut state = NativeState::default();
        let config = read_file(io, "config", &paths.codex_config)?;
        let auth = read_file(io, "auth", &paths.codex_auth)?;
        let catalog = read_file(io, "catalog", &paths.codex_catalog)?;
        state.files.insert("config".to_owned(), config);
        state.files.insert("auth".to_owned(), auth);
        state.files.insert("catalog".to_owned(), catalog);
        Ok(state)
    }

    fn parse_external_state(&self, _target: &Target, _paths: &TargetPaths, native: &NativeState) -> Result<ExternalState>
    {
        let mut external = ExternalState::default();
        external.fingerprints.insert("config".to_owned(), native.fingerprint("config"));
        external.fingerprints.insert("auth".to_owned(), native.fingerprint("auth"));
        external.fingerprints.insert("catalog".to_owned(), native.fingerprint("catalog"));

        let mut managed = empty_managed();
        if let Some(contents) = native.contents("config") {
            match std::str::from_utf8(contents)
                .map_err(|error| error.to_string())
                .and_then(|text| text.parse::<DocumentMut>().map_err(|error| redact_text(&error.to_string())))
            {
                Ok(document) => match managed_from_document(&document) {
                    Ok(values) => managed = values,
                    Err(error) => {
                        external.parse_errors.insert("config".to_owned(), redact_text(&error.to_string()));
                    }
                },
                Err(error) => {
                    external.parse_errors.insert("config".to_owned(), error);
                }
            }
        }
        external.managed = managed;

        let auth_kind = classify_auth(native.contents("auth"), &mut external);
        external.secret_presence.insert("auth.OPENAI_API_KEY".to_owned(), auth_kind == AuthKind::AkmuxThirdParty);
        if auth_kind == AuthKind::AkmuxThirdParty {
            if let Some(api_key) = auth_api_key(native.contents("auth")) {
                external.secret_digests.insert("auth.OPENAI_API_KEY".to_owned(), fingerprint_for(api_key.as_bytes()));
            }
        }
        external.auth = Some(AuthState {
            present: native.contents("auth").is_some(),
            kind: auth_kind,
        });
        Ok(external)
    }

    fn plan(&self, context: &PlanContext<'_>, profile: &Profile) -> Result<ApplyPlan>
    {
        if context.external.has_parse_error() {
            let (file, reason) = context
                .external
                .parse_errors
                .iter()
                .next()
                .map(|(file, reason)| (file.clone(), reason.clone()))
                .unwrap_or_else(|| ("config".to_owned(), "unknown parse error".to_owned()));
            let path = context.native.file(&file).map(|native_file| native_file.path.host.clone()).unwrap_or_default();
            return Err(Error::CorruptNativeFile { path, reason });
        }

        let existing = context.native.contents("config");
        let mut config: DocumentMut = match existing {
            Some(contents) => {
                let text = std::str::from_utf8(contents).map_err(|error: std::str::Utf8Error| Error::parse(&context.paths.codex_config.host, error.to_string()))?;
                text.parse::<DocumentMut>()
                    .map_err(|error: toml_edit::TomlError| Error::parse(&context.paths.codex_config.host, redact_text(&error.to_string())))?
            }
            None => DocumentMut::new(),
        };

        validate_provider_shapes(&config)?;

        let (name, base_url, catalog, default_slug, default_effort) = match profile.mode {
            ProfileMode::Official => ("OpenAI".to_owned(), OFFICIAL_CODEX_BASE_URL.to_owned(), None, None, None),
            ProfileMode::ThirdParty => {
                let settings = profile
                    .codex
                    .as_ref()
                    .ok_or_else(|| Error::invalid(format!("profile {} has no Codex settings", profile.id)))?;
                settings.validate()?;
                let (slug, effort) = settings
                    .catalog
                    .as_ref()
                    .map(|catalog| {
                        let model = catalog.default_model().expect("validated catalog always has a default model");
                        (Some(model.slug.clone()), Some(model.default_reasoning_effort.clone()))
                    })
                    .unwrap_or((None, None));
                (codex_provider_name(profile), settings.base_url.clone(), settings.catalog.as_ref(), slug, effort)
            }
        };

        let mut warnings = Vec::new();
        let mut expected = ExpectedState::default();
        let mut writes = Vec::new();
        let mut removals = Vec::new();
        let mut backups = Vec::new();
        let mut generated_files = Vec::new();

        set_managed_provider(&mut config, &name, &base_url)?;
        config["model_provider"] = toml_edit::value(MANAGED_CODEX_PROVIDER_ID);

        // Catalog handling.
        if let Some(catalog) = catalog {
            let catalog_json = catalog.to_codex_json()?;
            let mut bytes = serde_json::to_vec_pretty(&catalog_json).map_err(|error| Error::Other(format!("could not serialize Codex Catalog: {error}")))?;
            bytes.push(b'\n');
            let slug = default_slug.expect("catalog has default slug");
            let effort = default_effort.expect("catalog has default effort");
            config["model"] = toml_edit::value(slug);
            config["model_reasoning_effort"] = toml_edit::value(effort);
            config["model_catalog_json"] = toml_edit::value(context.paths.codex_catalog.native.clone());
            if context.native.contents("catalog") != Some(bytes.as_slice()) {
                if let Some(input) = backup_input(context.native, "catalog", Some("generated_catalog")) {
                    backups.push(input);
                }
                writes.push(PlannedWrite {
                    logical_name: "catalog".to_owned(),
                    path: context.paths.codex_catalog.clone(),
                    contents: crate::adapters::FileContents(bytes.clone()),
                    private: true,
                    classification: Some("generated_catalog".to_owned()),
                });
            }
            expected.file_fingerprints.insert("catalog".to_owned(), fingerprint_for(&bytes));
            generated_files.push(context.paths.codex_catalog.native.clone());
        } else {
            remove_managed_catalog_reference(&mut config, context);
            maybe_remove_managed_model(&mut config, context);
            if context.native.contents("catalog").is_some() {
                if let Some(input) = backup_input(context.native, "catalog", Some("generated_catalog")) {
                    backups.push(input);
                }
                removals.push(PlannedRemoval {
                    logical_name: "catalog".to_owned(),
                    path: context.paths.codex_catalog.clone(),
                    classification: Some("generated_catalog".to_owned()),
                });
            }
            expected.file_fingerprints.insert("catalog".to_owned(), missing_fingerprint());
        }

        // Auth handling.
        let auth_kind = context.external.auth.as_ref().map(|auth| auth.kind).unwrap_or(AuthKind::Missing);
        match profile.mode {
            ProfileMode::ThirdParty => {
                let secret = required_secret(context, &profile.id)?;
                if secret.is_empty() {
                    return Err(Error::MissingCredential(profile.id.clone()));
                }
                let mut auth = Map::new();
                auth.insert("OPENAI_API_KEY".to_owned(), Value::String(secret.expose().to_owned()));
                let mut bytes = serde_json::to_vec_pretty(&Value::Object(auth)).map_err(|error| Error::Other(format!("could not serialize auth.json: {error}")))?;
                bytes.push(b'\n');
                if context.native.contents("auth") != Some(bytes.as_slice()) {
                    if auth_kind == AuthKind::Unknown {
                        warnings.push("The existing auth.json was not recognized and has been backed up before being replaced.".to_owned());
                    }
                    if auth_kind == AuthKind::Official {
                        warnings.push("The official Codex auth.json was backed up before the third-party key was applied.".to_owned());
                    }
                    if let Some(input) = backup_input(context.native, "auth", auth_kind.classification()) {
                        backups.push(input);
                    }
                    writes.push(PlannedWrite {
                        logical_name: "auth".to_owned(),
                        path: context.paths.codex_auth.clone(),
                        contents: crate::adapters::FileContents(bytes.clone()),
                        private: true,
                        classification: Some("third_party_auth".to_owned()),
                    });
                }
                expected.file_fingerprints.insert("auth".to_owned(), fingerprint_for(&bytes));
                expected.secret_presence.insert("auth.OPENAI_API_KEY".to_owned(), true);
                expected
                    .secret_digests
                    .insert("auth.OPENAI_API_KEY".to_owned(), fingerprint_for(secret.expose().as_bytes()));
            }
            ProfileMode::Official => {
                expected.secret_presence.insert("auth.OPENAI_API_KEY".to_owned(), false);
                if auth_kind == AuthKind::AkmuxThirdParty {
                    if let Some(bytes) = &context.official_auth_restore {
                        if let Some(input) = backup_input(context.native, "auth", Some("third_party_auth")) {
                            backups.push(input);
                        }
                        writes.push(PlannedWrite {
                            logical_name: "auth".to_owned(),
                            path: context.paths.codex_auth.clone(),
                            contents: crate::adapters::FileContents(bytes.clone()),
                            private: true,
                            classification: Some("official_auth".to_owned()),
                        });
                        expected.file_fingerprints.insert("auth".to_owned(), fingerprint_for(bytes));
                        warnings.push("The official Codex auth.json saved in a previous backup was restored.".to_owned());
                    } else {
                        if let Some(input) = backup_input(context.native, "auth", Some("third_party_auth")) {
                            backups.push(input);
                        }
                        removals.push(PlannedRemoval {
                            logical_name: "auth".to_owned(),
                            path: context.paths.codex_auth.clone(),
                            classification: Some("third_party_auth".to_owned()),
                        });
                        expected.file_fingerprints.insert("auth".to_owned(), missing_fingerprint());
                        warnings.push("The Akmux third-party key was removed from auth.json. Run `codex login` for official access.".to_owned());
                    }
                }
            }
        }

        let config_bytes = config.to_string().into_bytes();
        let config_changed = existing != Some(config_bytes.as_slice());
        if config_changed {
            if let Some(input) = backup_input(context.native, "config", Some("codex_config")) {
                backups.push(input);
            }
            writes.insert(
                0,
                PlannedWrite {
                    logical_name: "config".to_owned(),
                    path: context.paths.codex_config.clone(),
                    contents: crate::adapters::FileContents(config_bytes.clone()),
                    private: true,
                    classification: Some("codex_config".to_owned()),
                },
            );
        }
        expected.file_fingerprints.insert("config".to_owned(), fingerprint_for(&config_bytes));

        let mut managed = managed_from_document(&config)?;
        if catalog.is_none() {
            // Do not claim ownership over pre-existing unmanaged model/catalog keys.
            for key in ["model", "model_reasoning_effort", "model_catalog_json"] {
                managed.remove(key);
            }
        }
        expected.managed = managed;

        Ok(ApplyPlan {
            writes,
            removals,
            backups,
            expected,
            generated_files,
            warnings,
        })
    }

    fn verify(&self, target: &Target, paths: &TargetPaths, native: &NativeState, expected: &ExpectedState) -> Result<VerificationResult>
    {
        let external = self.parse_external_state(target, paths, native)?;
        Ok(verify_common(&external, expected))
    }
}

fn empty_managed() -> BTreeMap<String, Value>
{
    let mut managed = BTreeMap::new();
    managed.insert("model_provider".to_owned(), Value::Null);
    for key in MANAGED_PROVIDER_KEYS {
        managed.insert(format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.{key}"), Value::Null);
    }
    for key in ["model", "model_reasoning_effort", "model_catalog_json"] {
        managed.insert(key.to_owned(), Value::Null);
    }
    managed
}

fn managed_from_document(document: &DocumentMut) -> Result<BTreeMap<String, Value>>
{
    let mut managed = empty_managed();
    managed.insert(
        "model_provider".to_owned(),
        document
            .get("model_provider")
            .and_then(Item::as_str)
            .map(|value| Value::String(value.to_owned()))
            .unwrap_or(Value::Null),
    );
    let providers = document.get("model_providers");
    if providers.is_some_and(|item| !item.is_table()) {
        return Err(Error::TomlCompatibility("model_providers must be a TOML table".to_owned()));
    }
    let provider = providers.and_then(Item::as_table).and_then(|providers| providers.get(MANAGED_CODEX_PROVIDER_ID));
    if provider.is_some_and(|item| !item.is_table()) {
        return Err(Error::TomlCompatibility(format!("model_providers.{MANAGED_CODEX_PROVIDER_ID} must be a TOML table")));
    }
    let provider = provider.and_then(Item::as_table);
    for key in MANAGED_PROVIDER_KEYS {
        let value = match key {
            "requires_openai_auth" => provider
                .and_then(|provider| provider.get(key))
                .and_then(Item::as_bool)
                .map(Value::Bool)
                .unwrap_or(Value::Null),
            _ => provider
                .and_then(|provider| provider.get(key))
                .and_then(Item::as_str)
                .map(|value| Value::String(value.to_owned()))
                .unwrap_or(Value::Null),
        };
        managed.insert(format!("model_providers.{MANAGED_CODEX_PROVIDER_ID}.{key}"), value);
    }
    for key in ["model", "model_reasoning_effort", "model_catalog_json"] {
        managed.insert(
            key.to_owned(),
            document.get(key).and_then(Item::as_str).map(|value| Value::String(value.to_owned())).unwrap_or(Value::Null),
        );
    }
    Ok(managed)
}

fn validate_provider_shapes(document: &DocumentMut) -> Result<()>
{
    if document.get("model_providers").is_some_and(|item| !item.is_table()) {
        return Err(Error::TomlCompatibility("model_providers must be a TOML table; refusing to overwrite".to_owned()));
    }
    if document
        .get("model_providers")
        .and_then(Item::as_table)
        .and_then(|providers| providers.get(MANAGED_CODEX_PROVIDER_ID))
        .is_some_and(|item| !item.is_table())
    {
        return Err(Error::TomlCompatibility(format!(
            "model_providers.{MANAGED_CODEX_PROVIDER_ID} must be a TOML table; refusing to overwrite"
        )));
    }
    Ok(())
}

fn set_managed_provider(document: &mut DocumentMut, name: &str, base_url: &str) -> Result<()>
{
    validate_provider_shapes(document)?;
    if document.get("model_providers").is_none() {
        let mut providers = Table::new();
        providers.set_implicit(true);
        document.as_table_mut().insert("model_providers", Item::Table(providers));
    }
    let providers = document.get_mut("model_providers").and_then(Item::as_table_mut).expect("validated table");
    if providers.iter().all(|(_, item)| item.is_table()) {
        providers.set_implicit(true);
    }
    if providers.get(MANAGED_CODEX_PROVIDER_ID).is_none() {
        providers.insert(MANAGED_CODEX_PROVIDER_ID, Item::Table(Table::new()));
    }
    let provider = providers.get_mut(MANAGED_CODEX_PROVIDER_ID).and_then(Item::as_table_mut).expect("validated table");
    provider.insert("name", toml_edit::value(name));
    provider.insert("base_url", toml_edit::value(base_url));
    provider.insert("wire_api", toml_edit::value("responses"));
    provider.insert("requires_openai_auth", toml_edit::value(true));
    Ok(())
}

fn remove_managed_catalog_reference(document: &mut DocumentMut, context: &PlanContext<'_>)
{
    let current = document.get("model_catalog_json").and_then(Item::as_str).map(ToOwned::to_owned);
    let previous = context
        .tool_state
        .applied
        .as_ref()
        .and_then(|applied| applied.managed.get("model_catalog_json"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let owns_reference = current.as_deref() == Some(context.paths.codex_catalog.native.as_str()) || previous.is_some() && previous == current;
    if owns_reference {
        document.as_table_mut().remove("model_catalog_json");
    }
}

fn maybe_remove_managed_model(document: &mut DocumentMut, context: &PlanContext<'_>)
{
    let Some(applied) = context.tool_state.applied.as_ref() else {
        return;
    };
    for key in ["model", "model_reasoning_effort"] {
        let previous = applied.managed.get(key).and_then(Value::as_str);
        let current = document.get(key).and_then(Item::as_str);
        if let (Some(previous), Some(current)) = (previous, current) {
            if previous == current {
                document.as_table_mut().remove(key);
            }
        }
    }
}

/// Classifies the raw bytes of a Codex `auth.json` file without writing anything.
pub(crate) fn classify_auth_bytes(contents: Option<&[u8]>) -> AuthKind
{
    let mut external = ExternalState::default();
    classify_auth(contents, &mut external)
}

fn auth_api_key(contents: Option<&[u8]>) -> Option<String>
{
    let contents = contents?;
    let value: Value = serde_json::from_slice(contents).ok()?;
    value
        .as_object()
        .and_then(|object| object.get("OPENAI_API_KEY").or_else(|| object.get("openai_api_key")))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn classify_auth(contents: Option<&[u8]>, external: &mut ExternalState) -> AuthKind
{
    let Some(contents) = contents else {
        return AuthKind::Missing;
    };
    let value: Value = match serde_json::from_slice(contents) {
        Ok(value) => value,
        Err(error) => {
            external.parse_errors.insert("auth".to_owned(), error.to_string());
            return AuthKind::Unknown;
        }
    };
    let Some(object) = value.as_object() else {
        external.parse_errors.insert("auth".to_owned(), "auth.json root must be a JSON object".to_owned());
        return AuthKind::Unknown;
    };
    if object.get("tokens").and_then(Value::as_object).is_some_and(|tokens| {
        ["access_token", "id_token", "refresh_token"]
            .iter()
            .any(|key| tokens.get(*key).and_then(Value::as_str).is_some_and(|value| !value.is_empty()))
    }) {
        return AuthKind::Official;
    }
    if object
        .get("OPENAI_API_KEY")
        .or_else(|| object.get("openai_api_key"))
        .and_then(Value::as_str)
        .is_some_and(|value| !value.is_empty())
    {
        return AuthKind::AkmuxThirdParty;
    }
    AuthKind::Unknown
}

/// Reads a Codex config from disk for import previews without mutating it.
pub fn read_config_document(path: &std::path::Path) -> Result<DocumentMut>
{
    let bytes = files::read_optional(path)?.ok_or_else(|| Error::Other(format!("{} does not exist", path.display())))?;
    let text = std::str::from_utf8(&bytes).map_err(|error: std::str::Utf8Error| Error::parse(path, error.to_string()))?;
    text.parse::<DocumentMut>().map_err(|error: toml_edit::TomlError| Error::parse(path, error.to_string()))
}

/// Convenience for the catalog editor: validate a catalog independent of a
/// target.
pub fn validate_catalog(catalog: &CodexCatalog) -> Result<()>
{
    catalog.validate()
}

#[cfg(test)]
mod tests
{
    use super::*;

    fn classify(raw: &str) -> AuthKind
    {
        let mut external = ExternalState::default();
        classify_auth(Some(raw.as_bytes()), &mut external)
    }

    #[test]
    fn classifies_official_and_third_party_auth()
    {
        assert_eq!(classify(r#"{"tokens":{"access_token":"a","refresh_token":"b"}}"#), AuthKind::Official);
        assert_eq!(classify(r#"{"OPENAI_API_KEY":"sk-1234567890"}"#), AuthKind::AkmuxThirdParty);
        assert_eq!(classify(r#"{}"#), AuthKind::Unknown);
    }

    #[test]
    fn managed_values_distinguish_absent_and_present()
    {
        let document: DocumentMut = r#"
model_provider = "akmux"
[model_providers.akmux]
name = "OpenAI"
base_url = "https://chatgpt.com/backend-api/codex"
wire_api = "responses"
requires_openai_auth = true
"#
        .parse()
        .unwrap();
        let managed = managed_from_document(&document).unwrap();
        assert_eq!(managed["model_provider"], Value::String("akmux".to_owned()));
        assert_eq!(managed["model"], Value::Null);
        assert_eq!(managed["model_providers.akmux.base_url"], Value::String("https://chatgpt.com/backend-api/codex".to_owned()));
    }
}
