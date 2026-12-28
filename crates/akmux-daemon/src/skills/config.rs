use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use akmux_protocol::*;
use serde_json::{Map, Value};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

use super::fs_ops::write_atomic_bytes;

pub(crate) fn read_codex_disabled_paths(config_toml: &Path) -> BTreeSet<String>
{
    let mut out = BTreeSet::new();
    let Ok(raw) = fs::read_to_string(config_toml) else {
        return out;
    };
    let Ok(doc) = raw.parse::<DocumentMut>() else {
        return out;
    };
    if let Some(arr) = doc
        .get("skills")
        .and_then(Item::as_table_like)
        .and_then(|t| t.get("config"))
        .and_then(Item::as_array_of_tables)
    {
        for tbl in arr.iter() {
            let enabled = tbl.get("enabled").and_then(Item::as_bool).unwrap_or(true);
            if !enabled {
                if let Some(p) = tbl.get("path").and_then(Item::as_str) {
                    let canon = crate::storage::canonicalize_clean(Path::new(p))
                        .map(|c| c.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| p.to_owned());
                    out.insert(canon);
                }
            }
        }
    }
    out
}

pub(crate) fn write_codex_skill_enabled(config_toml: &Path, canon_path: &str, enabled: bool) -> Result<(), RpcError>
{
    if let Some(parent) = config_toml.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let raw = fs::read_to_string(config_toml).unwrap_or_default();
    let mut doc = raw
        .parse::<DocumentMut>()
        .map_err(|e| RpcError::new(RpcErrorCode::Conflict, format!("invalid codex config.toml: {e}")))?;

    if !doc.contains_key("skills") {
        let mut t = Table::new();
        t.set_implicit(true);
        doc["skills"] = Item::Table(t);
    }
    let skills_tbl = doc["skills"]
        .as_table_mut()
        .ok_or_else(|| RpcError::new(RpcErrorCode::Conflict, "codex config.toml `skills` is not a table"))?;
    if !skills_tbl.contains_key("config") {
        skills_tbl["config"] = Item::ArrayOfTables(ArrayOfTables::new());
    }
    let arr = skills_tbl["config"]
        .as_array_of_tables_mut()
        .ok_or_else(|| RpcError::new(RpcErrorCode::Conflict, "codex config.toml `skills.config` is not an array of tables"))?;

    let mut found_idx = None;
    for (idx, tbl) in arr.iter().enumerate() {
        if let Some(p) = tbl.get("path").and_then(Item::as_str) {
            let existing_canon = crate::storage::canonicalize_clean(Path::new(p))
                .map(|c| c.to_string_lossy().into_owned())
                .unwrap_or_else(|_| p.to_owned());
            if existing_canon == canon_path {
                found_idx = Some(idx);
                break;
            }
        }
    }

    if enabled {
        if let Some(idx) = found_idx {
            arr.remove(idx);
        }
    } else if let Some(idx) = found_idx {
        if let Some(tbl) = arr.get_mut(idx) {
            tbl["enabled"] = toml_edit::value(false);
        }
    } else {
        let mut entry = Table::new();
        entry["path"] = toml_edit::value(canon_path);
        entry["enabled"] = toml_edit::value(false);
        arr.push(entry);
    }

    write_atomic_bytes(config_toml, doc.to_string().as_bytes())?;
    Ok(())
}

pub(crate) fn read_json_disabled_skills(settings_path: &Path) -> BTreeSet<String>
{
    let mut out = BTreeSet::new();
    let Ok(raw) = fs::read_to_string(settings_path) else {
        return out;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return out;
    };
    if let Some(arr) = val.get("disabledSkills").and_then(Value::as_array) {
        for item in arr {
            if let Some(s) = item.as_str() {
                let canon = crate::storage::canonicalize_clean(Path::new(s))
                    .map(|c| c.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| s.to_owned());
                out.insert(canon);
            }
        }
    }
    out
}

pub(crate) fn write_json_skill_disabled(settings_path: &Path, canon_path: &str, disabled: bool) -> Result<(), RpcError>
{
    if let Some(parent) = settings_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut obj = if settings_path.is_file() {
        let raw = fs::read_to_string(settings_path).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
        serde_json::from_str::<Map<String, Value>>(&raw).map_err(|e| RpcError::new(RpcErrorCode::Conflict, format!("invalid JSON settings: {e}")))?
    } else {
        Map::new()
    };

    let mut set: BTreeSet<String> = obj
        .get("disabledSkills")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(ToOwned::to_owned).collect())
        .unwrap_or_default();

    if disabled {
        set.insert(canon_path.to_owned());
    } else {
        set.retain(|item| {
            let ic = crate::storage::canonicalize_clean(Path::new(item))
                .map(|c| c.to_string_lossy().into_owned())
                .unwrap_or_else(|_| item.clone());
            ic != canon_path
        });
    }

    if set.is_empty() {
        obj.remove("disabledSkills");
    } else {
        obj.insert("disabledSkills".into(), Value::Array(set.into_iter().map(Value::String).collect()));
    }

    let mut out = serde_json::to_vec_pretty(&obj).map_err(|e| RpcError::new(RpcErrorCode::Internal, e.to_string()))?;
    out.push(b'\n');
    write_atomic_bytes(settings_path, &out)?;
    Ok(())
}
