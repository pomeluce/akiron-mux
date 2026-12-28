use serde_json::Value;
use std::collections::BTreeMap;
use toml_edit::{DocumentMut, Item, Table};

use crate::adapters::PlanContext;
use crate::core::catalog::CodexCatalog;
use crate::core::error::{Error, Result};
use crate::core::files;
use crate::core::model::MANAGED_CODEX_PROVIDER_ID;

const MANAGED_PROVIDER_KEYS: [&str; 4] = ["name", "base_url", "wire_api", "requires_openai_auth"];

pub(super) fn empty_managed() -> BTreeMap<String, Value>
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

pub(super) fn managed_from_document(document: &DocumentMut) -> Result<BTreeMap<String, Value>>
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

pub(super) fn validate_provider_shapes(document: &DocumentMut) -> Result<()>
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

pub(super) fn set_managed_provider(document: &mut DocumentMut, name: &str, base_url: &str) -> Result<()>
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

pub(super) fn remove_managed_catalog_reference(document: &mut DocumentMut, context: &PlanContext<'_>)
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

pub(super) fn maybe_remove_managed_model(document: &mut DocumentMut, context: &PlanContext<'_>)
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
