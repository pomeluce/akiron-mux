//! SQLite storage operations for Built-in Browser extensions, passwords metadata, and autofill contacts.

use akmux_protocol::*;
use rusqlite::{params, OptionalExtension};

use super::{now_rfc3339, DaemonStorage, StorageError, StorageResult};

impl DaemonStorage
{
    pub fn list_browser_extensions(&self) -> StorageResult<Vec<BrowserExtensionEntry>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT id, name, version, path, source_url, enabled FROM browser_extensions ORDER BY name ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok(BrowserExtensionEntry {
                id: row.get(0)?,
                name: row.get(1)?,
                version: row.get(2)?,
                path: row.get(3)?,
                source_url: row.get(4)?,
                enabled: row.get::<_, i64>(5)? != 0,
                description: None,
                options_url: None,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn upsert_browser_extension(&self, entry: &BrowserExtensionEntry) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO browser_extensions (id, name, version, path, source_url, enabled, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                version = excluded.version,
                path = excluded.path,
                source_url = excluded.source_url,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at",
            params![entry.id, entry.name, entry.version, entry.path, entry.source_url, i64::from(entry.enabled), now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn toggle_browser_extension(&self, extension_id: &str, enabled: bool) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE browser_extensions SET enabled = ?2, updated_at = ?3 WHERE id = ?1",
            params![extension_id, i64::from(enabled), now_rfc3339()],
        )?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("browser extension {extension_id}")));
        }
        Ok(())
    }

    pub fn delete_browser_extension(&self, extension_id: &str) -> StorageResult<Option<BrowserExtensionEntry>>
    {
        let conn = self.lock()?;
        let existing = conn
            .query_row(
                "SELECT id, name, version, path, source_url, enabled FROM browser_extensions WHERE id = ?1",
                params![extension_id],
                |row| {
                    Ok(BrowserExtensionEntry {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        version: row.get(2)?,
                        path: row.get(3)?,
                        source_url: row.get(4)?,
                        enabled: row.get::<_, i64>(5)? != 0,
                        description: None,
                        options_url: None,
                    })
                },
            )
            .optional()?;
        if existing.is_some() {
            conn.execute("DELETE FROM browser_extensions WHERE id = ?1", params![extension_id])?;
        }
        Ok(existing)
    }

    pub fn list_browser_passwords(&self) -> StorageResult<Vec<BrowserPasswordEntry>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT id, origin, username, updated_at FROM browser_passwords ORDER BY origin ASC, username ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok(BrowserPasswordEntry {
                id: row.get(0)?,
                origin: row.get(1)?,
                username: row.get(2)?,
                updated_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_browser_password(&self, id: &str, origin: &str, username: &str, secret_placeholder: &str) -> StorageResult<BrowserPasswordEntry>
    {
        let conn = self.lock()?;
        let now = now_rfc3339();
        conn.execute(
            "INSERT INTO browser_passwords (id, origin, username, secret_b64, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, origin.trim(), username.trim(), secret_placeholder, now],
        )?;
        Ok(BrowserPasswordEntry {
            id: id.to_owned(),
            origin: origin.trim().to_owned(),
            username: username.trim().to_owned(),
            updated_at: now,
        })
    }

    pub fn delete_browser_password(&self, id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute("DELETE FROM browser_passwords WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_browser_contacts(&self) -> StorageResult<Vec<BrowserContactEntry>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT id, full_name, email, phone, address FROM browser_contacts ORDER BY updated_at DESC")?;
        let rows = stmt.query_map([], |row| {
            Ok(BrowserContactEntry {
                id: row.get(0)?,
                full_name: row.get(1)?,
                email: row.get(2)?,
                phone: row.get(3)?,
                address: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn save_browser_contact(&self, mut contact: BrowserContactEntry) -> StorageResult<BrowserContactEntry>
    {
        let conn = self.lock()?;
        if contact.id.trim().is_empty() {
            contact.id = format!("cnt-{}", uuid::Uuid::new_v4());
        }
        conn.execute(
            "INSERT INTO browser_contacts (id, full_name, email, phone, address, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                full_name = excluded.full_name,
                email = excluded.email,
                phone = excluded.phone,
                address = excluded.address,
                updated_at = excluded.updated_at",
            params![contact.id, contact.full_name, contact.email, contact.phone, contact.address, now_rfc3339()],
        )?;
        Ok(contact)
    }

    pub fn delete_browser_contact(&self, id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute("DELETE FROM browser_contacts WHERE id = ?1", params![id])?;
        Ok(())
    }
}
