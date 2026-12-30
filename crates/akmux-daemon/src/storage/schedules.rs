//! SQLite storage operations for Scheduled Tasks, Schedule Runs, Authorized Devices, and Push Targets.

use std::collections::HashMap;

use akmux_protocol::*;
use rusqlite::{params, OptionalExtension};

use super::{DaemonStorage, StorageError, StorageResult};

impl DaemonStorage
{
    pub(super) fn invalidate_schedule_summary_cache(&self)
    {
        if let Ok(mut guard) = self.schedule_summary_cache.lock() {
            *guard = None;
        }
    }

    /// Cached thread-bound scheduled-task counts & earliest next run timestamps (`L4`).
    /// Eliminates per-event full SQLite table scans in `decorate_live_summaries`.
    pub fn list_thread_schedule_summaries(&self) -> StorageResult<HashMap<ThreadId, (u32, Option<String>)>>
    {
        if let Ok(guard) = self.schedule_summary_cache.lock() {
            if let Some(cached) = guard.as_ref() {
                return Ok(cached.clone());
            }
        }
        let tasks = self.list_scheduled_tasks()?;
        let mut map: HashMap<ThreadId, (u32, Option<String>)> = HashMap::new();
        for task in tasks {
            if let ScheduleExecutionTarget::ThreadBound { thread_id, .. } = task.target {
                let entry = map.entry(thread_id).or_insert((0, None));
                entry.0 = entry.0.saturating_add(1);
                if let Some(next_at) = task.next_run_at {
                    let replace = entry.1.as_ref().is_none_or(|cur| next_at < *cur);
                    if replace {
                        entry.1 = Some(next_at);
                    }
                }
            }
        }
        if let Ok(mut guard) = self.schedule_summary_cache.lock() {
            *guard = Some(map.clone());
        }
        Ok(map)
    }

    pub fn save_scheduled_task(&self, task: &ScheduledTask) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let data = serde_json::to_string(task)?;
        conn.execute(
            "INSERT INTO scheduled_tasks (id, json_data, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET json_data = excluded.json_data, updated_at = excluded.updated_at",
            params![task.id, data, task.updated_at],
        )?;
        drop(conn);
        self.invalidate_schedule_summary_cache();
        Ok(())
    }

    pub fn list_scheduled_tasks(&self) -> StorageResult<Vec<ScheduledTask>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT json_data FROM scheduled_tasks ORDER BY updated_at DESC")?;
        let mut out = Vec::new();
        for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
            if let Ok(task) = serde_json::from_str::<ScheduledTask>(&row?) {
                out.push(task);
            }
        }
        Ok(out)
    }

    pub fn delete_scheduled_task(&self, task_id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM scheduled_tasks WHERE id = ?1", params![task_id])?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("scheduled task {task_id}")));
        }
        drop(conn);
        self.invalidate_schedule_summary_cache();
        Ok(())
    }

    pub fn save_schedule_run(&self, record: &ScheduleRunRecord) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let data = serde_json::to_string(record)?;
        conn.execute(
            "INSERT INTO schedule_runs (id, task_id, json_data, triggered_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET json_data = excluded.json_data",
            params![record.id, record.task_id, data, record.triggered_at],
        )?;
        Ok(())
    }

    pub fn list_schedule_runs(&self, limit: usize) -> StorageResult<Vec<ScheduleRunRecord>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT json_data FROM schedule_runs ORDER BY triggered_at DESC LIMIT ?1")?;
        let mut out = Vec::new();
        for row in stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0))? {
            if let Ok(rec) = serde_json::from_str::<ScheduleRunRecord>(&row?) {
                out.push(rec);
            }
        }
        Ok(out)
    }

    pub fn register_authorized_device(&self, dev: &AuthorizedDeviceInfo, push_enc_key_b64: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        // Prevent device_id spoofing from overwriting another device's pubkey or push_enc_key_b64!
        let existing_pubkey: Option<String> = conn
            .query_row("SELECT device_static_pubkey FROM authorized_devices WHERE device_id = ?1", params![dev.device_id], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(existing) = existing_pubkey {
            if existing != dev.device_static_pubkey {
                return Err(StorageError::Invalid(format!("device_id `{}` is already bound to another public key", dev.device_id)));
            }
        }
        conn.execute(
            "INSERT INTO authorized_devices (device_id, device_name, device_platform, device_static_pubkey, paired_at, last_seen_at, push_enc_key_b64)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(device_static_pubkey) DO UPDATE SET
                device_name = excluded.device_name,
                device_platform = excluded.device_platform,
                last_seen_at = excluded.last_seen_at,
                push_enc_key_b64 = COALESCE(excluded.push_enc_key_b64, authorized_devices.push_enc_key_b64)",
            params![
                dev.device_id,
                dev.device_name,
                dev.device_platform,
                dev.device_static_pubkey,
                dev.paired_at,
                dev.last_seen_at,
                push_enc_key_b64
            ],
        )?;
        Ok(())
    }

    pub fn touch_device_last_seen(&self, device_id: &str, seen_at: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute("UPDATE authorized_devices SET last_seen_at = ?2 WHERE device_id = ?1", params![device_id, seen_at])?;
        Ok(())
    }

    pub fn update_device_push_token(&self, device_id: &str, push_token: Option<&str>) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let changed = conn.execute("UPDATE authorized_devices SET push_token = ?2 WHERE device_id = ?1", params![device_id, push_token])?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("device {device_id}")));
        }
        Ok(())
    }

    /// Returns `(device_id, push_token, push_enc_key_b64)` for every authorized device that registered a push token.
    pub fn list_push_targets(&self) -> StorageResult<Vec<(String, String, String)>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT device_id, push_token, push_enc_key_b64
             FROM authorized_devices
             WHERE push_token IS NOT NULL AND push_token != ''
               AND push_enc_key_b64 IS NOT NULL AND push_enc_key_b64 != ''",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_authorized_devices(&self) -> StorageResult<Vec<AuthorizedDeviceInfo>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT device_id, device_name, device_platform, device_static_pubkey, paired_at, last_seen_at, push_token
             FROM authorized_devices ORDER BY paired_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let push_token: Option<String> = r.get(6)?;
            Ok(AuthorizedDeviceInfo {
                device_id: r.get(0)?,
                device_name: r.get(1)?,
                device_platform: r.get(2)?,
                device_static_pubkey: r.get(3)?,
                paired_at: r.get(4)?,
                last_seen_at: r.get(5)?,
                push_registered: push_token.is_some(),
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn find_device_by_pubkey(&self, pubkey: &str) -> StorageResult<Option<AuthorizedDeviceInfo>>
    {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT device_id, device_name, device_platform, device_static_pubkey, paired_at, last_seen_at, push_token
                 FROM authorized_devices WHERE device_static_pubkey = ?1",
                params![pubkey],
                |r| {
                    let push_token: Option<String> = r.get(6)?;
                    Ok(AuthorizedDeviceInfo {
                        device_id: r.get(0)?,
                        device_name: r.get(1)?,
                        device_platform: r.get(2)?,
                        device_static_pubkey: r.get(3)?,
                        paired_at: r.get(4)?,
                        last_seen_at: r.get(5)?,
                        push_registered: push_token.is_some(),
                    })
                },
            )
            .optional()?)
    }

    pub fn revoke_authorized_device(&self, device_id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM authorized_devices WHERE device_id = ?1", params![device_id])?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("device {device_id}")));
        }
        Ok(())
    }
}
