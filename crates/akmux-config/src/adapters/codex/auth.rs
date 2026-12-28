use serde_json::Value;

use crate::adapters::{AuthKind, ExternalState};

/// Classifies the raw bytes of a Codex `auth.json` file without writing anything.
pub(crate) fn classify_auth_bytes(contents: Option<&[u8]>) -> AuthKind
{
    let mut external = ExternalState::default();
    classify_auth(contents, &mut external)
}

pub(super) fn auth_api_key(contents: Option<&[u8]>) -> Option<String>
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

pub(super) fn classify_auth(contents: Option<&[u8]>, external: &mut ExternalState) -> AuthKind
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
