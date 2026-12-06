use sha2::{Digest, Sha256};

pub const MISSING: &str = "missing";

pub fn sha256_hex(bytes: &[u8]) -> String
{
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

pub fn fingerprint(content: Option<&[u8]>) -> String
{
    content.map(sha256_hex).unwrap_or_else(|| MISSING.to_owned())
}

pub fn is_missing(value: &str) -> bool
{
    value == MISSING
}

/// Stable fingerprint for a credential-free snapshot of managed values.
pub fn managed_fingerprint(values: &serde_json::Value) -> String
{
    let canonical = canonicalize_json(values);
    let serialized = serde_json::to_vec(&canonical).unwrap_or_default();
    sha256_hex(&serialized)
}

fn canonicalize_json(value: &serde_json::Value) -> serde_json::Value
{
    match value {
        serde_json::Value::Array(items) => serde_json::Value::Array(items.iter().map(canonicalize_json).collect()),
        serde_json::Value::Object(map) => {
            let mut entries: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            entries.sort_by_key(|(left, _)| *left);
            let mut sorted = serde_json::Map::new();
            for (k, v) in entries {
                sorted.insert(k.clone(), canonicalize_json(v));
            }
            serde_json::Value::Object(sorted)
        }
        other => other.clone(),
    }
}
