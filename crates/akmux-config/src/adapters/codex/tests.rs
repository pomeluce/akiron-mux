use super::auth::classify_auth;
use super::toml::managed_from_document;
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
