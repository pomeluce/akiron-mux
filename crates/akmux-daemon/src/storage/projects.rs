//! SQLite storage operations for Session Groups, Registered Projects, and Managed Worktrees.

use std::path::Path;

use akmux_protocol::*;
use rusqlite::{params, OptionalExtension};

use super::{normalize_path, now_rfc3339, paths_overlap, DaemonStorage, StorageError, StorageResult};

impl DaemonStorage
{
    // ---- Session Groups ----

    pub fn list_session_groups(&self) -> StorageResult<Vec<SessionGroup>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, sort_order, collapsed, created_at, updated_at
             FROM session_groups ORDER BY sort_order ASC, created_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SessionGroup {
                id: row.get(0)?,
                name: row.get(1)?,
                sort_order: row.get(2)?,
                collapsed: row.get::<_, i64>(3)? != 0,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn create_session_group(&self, name: &str) -> StorageResult<SessionGroup>
    {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(StorageError::Invalid("session group name must not be empty".into()));
        }
        let conn = self.lock()?;
        let next_order: i32 = conn
            .query_row("SELECT COALESCE(MAX(sort_order), -1) + 1 FROM session_groups", [], |row| row.get(0))
            .unwrap_or(0);
        let now = now_rfc3339();
        let group = SessionGroup {
            id: format!("grp-{}", uuid::Uuid::new_v4()),
            name: trimmed.to_owned(),
            sort_order: next_order,
            collapsed: false,
            created_at: now.clone(),
            updated_at: now,
        };
        conn.execute(
            "INSERT INTO session_groups (id, name, sort_order, collapsed, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![group.id, group.name, group.sort_order, 0i64, group.created_at, group.updated_at],
        )?;
        Ok(group)
    }

    pub fn update_session_group(&self, id: &str, name: Option<String>, collapsed: Option<bool>, sort_order: Option<i32>) -> StorageResult<SessionGroup>
    {
        let conn = self.lock()?;
        let mut group: SessionGroup = conn
            .query_row(
                "SELECT id, name, sort_order, collapsed, created_at, updated_at FROM session_groups WHERE id = ?1",
                params![id],
                |row| {
                    Ok(SessionGroup {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        sort_order: row.get(2)?,
                        collapsed: row.get::<_, i64>(3)? != 0,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| StorageError::NotFound(format!("session group {id}")))?;

        if let Some(n) = name {
            let trimmed = n.trim();
            if trimmed.is_empty() {
                return Err(StorageError::Invalid("session group name must not be empty".into()));
            }
            group.name = trimmed.to_owned();
        }
        if let Some(c) = collapsed {
            group.collapsed = c;
        }
        if let Some(order) = sort_order {
            group.sort_order = order;
        }
        group.updated_at = now_rfc3339();
        conn.execute(
            "UPDATE session_groups SET name = ?2, sort_order = ?3, collapsed = ?4, updated_at = ?5 WHERE id = ?1",
            params![group.id, group.name, group.sort_order, i64::from(group.collapsed), group.updated_at],
        )?;
        Ok(group)
    }

    /// Deletes the group without deleting its threads (they move back to ungrouped via ON DELETE SET NULL).
    pub fn delete_session_group(&self, id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM session_groups WHERE id = ?1", params![id])?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("session group {id}")));
        }
        Ok(())
    }

    // ---- Projects ----

    pub fn list_projects(&self) -> StorageResult<Vec<Project>>
    {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, root_path, alias, pinned, default_branch, setup_hook, created_at, updated_at
             FROM projects ORDER BY pinned DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Project {
                id: row.get(0)?,
                name: row.get(1)?,
                root_path: row.get(2)?,
                alias: row.get(3)?,
                pinned: row.get::<_, i64>(4)? != 0,
                default_branch: row.get(5)?,
                current_branch: None,
                is_dirty: false,
                setup_hook: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn register_project(&self, root_path: &str, alias: Option<String>, general_root: &str) -> StorageResult<Project>
    {
        let norm_root = normalize_path(root_path);
        if norm_root.is_empty() {
            return Err(StorageError::Invalid("project root path must not be empty".into()));
        }
        let norm_general = normalize_path(general_root);
        if !norm_general.is_empty() && paths_overlap(&norm_root, &norm_general) {
            return Err(StorageError::Invalid("project directory cannot overlap with Session Space general root directory".into()));
        }

        let conn = self.lock()?;
        if let Some(existing) = conn
            .query_row(
                "SELECT id, name, root_path, alias, pinned, default_branch, setup_hook, created_at, updated_at
                 FROM projects WHERE root_path = ?1",
                params![norm_root],
                |row| {
                    Ok(Project {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        root_path: row.get(2)?,
                        alias: row.get(3)?,
                        pinned: row.get::<_, i64>(4)? != 0,
                        default_branch: row.get(5)?,
                        current_branch: None,
                        is_dirty: false,
                        setup_hook: row.get(6)?,
                        created_at: row.get(7)?,
                        updated_at: row.get(8)?,
                    })
                },
            )
            .optional()?
        {
            return Ok(existing);
        }

        let default_name = Path::new(&norm_root)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Project")
            .to_owned();
        let now = now_rfc3339();
        let project = Project {
            id: format!("proj-{}", uuid::Uuid::new_v4()),
            name: default_name,
            root_path: norm_root,
            alias: alias.map(|a| a.trim().to_owned()).filter(|a| !a.is_empty()),
            pinned: false,
            default_branch: None,
            current_branch: None,
            is_dirty: false,
            setup_hook: None,
            created_at: now.clone(),
            updated_at: now,
        };
        conn.execute(
            "INSERT INTO projects (id, name, root_path, alias, pinned, default_branch, setup_hook, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                project.id,
                project.name,
                project.root_path,
                project.alias,
                0i64,
                project.default_branch,
                project.setup_hook,
                project.created_at,
                project.updated_at
            ],
        )?;
        Ok(project)
    }

    pub fn update_project(&self, id: &str, alias: Option<String>, pinned: Option<bool>, setup_hook: Option<String>) -> StorageResult<Project>
    {
        let conn = self.lock()?;
        let mut proj: Project = conn
            .query_row(
                "SELECT id, name, root_path, alias, pinned, default_branch, setup_hook, created_at, updated_at
                 FROM projects WHERE id = ?1",
                params![id],
                |row| {
                    Ok(Project {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        root_path: row.get(2)?,
                        alias: row.get(3)?,
                        pinned: row.get::<_, i64>(4)? != 0,
                        default_branch: row.get(5)?,
                        current_branch: None,
                        is_dirty: false,
                        setup_hook: row.get(6)?,
                        created_at: row.get(7)?,
                        updated_at: row.get(8)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| StorageError::NotFound(format!("project {id}")))?;

        if let Some(a) = alias {
            proj.alias = if a.trim().is_empty() { None } else { Some(a.trim().to_owned()) };
        }
        if let Some(p) = pinned {
            proj.pinned = p;
        }
        if let Some(hook) = setup_hook {
            proj.setup_hook = if hook.trim().is_empty() { None } else { Some(hook) };
        }
        proj.updated_at = now_rfc3339();
        conn.execute(
            "UPDATE projects SET alias = ?2, pinned = ?3, setup_hook = ?4, updated_at = ?5 WHERE id = ?1",
            params![proj.id, proj.alias, i64::from(proj.pinned), proj.setup_hook, proj.updated_at],
        )?;
        Ok(proj)
    }

    pub fn remove_project(&self, id: &str) -> StorageResult<()>
    {
        let conn = self.lock()?;
        let changed = conn.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        if changed == 0 {
            return Err(StorageError::NotFound(format!("project {id}")));
        }
        Ok(())
    }

    // ---- Worktrees ----

    pub fn list_worktrees(&self, project_id: Option<&str>) -> StorageResult<Vec<WorktreeInfo>>
    {
        let conn = self.lock()?;
        let mut out = Vec::new();
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, slug, branch, base_branch, path, allocated_port, created_at
                 FROM worktrees WHERE project_id = ?1 ORDER BY created_at DESC",
            )?;
            for row in stmt.query_map(params![pid], map_worktree_row)? {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, slug, branch, base_branch, path, allocated_port, created_at
                 FROM worktrees ORDER BY created_at DESC",
            )?;
            for row in stmt.query_map([], map_worktree_row)? {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn insert_worktree(&self, wt: &WorktreeInfo) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO worktrees (id, project_id, slug, branch, base_branch, path, allocated_port, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                wt.id,
                wt.project_id,
                wt.slug,
                wt.branch,
                wt.base_branch,
                normalize_path(&wt.path),
                wt.allocated_port.map(i64::from),
                wt.created_at
            ],
        )?;
        Ok(())
    }

    pub fn delete_worktree(&self, id: &str) -> StorageResult<Option<WorktreeInfo>>
    {
        let conn = self.lock()?;
        let wt = conn
            .query_row(
                "SELECT id, project_id, slug, branch, base_branch, path, allocated_port, created_at FROM worktrees WHERE id = ?1",
                params![id],
                map_worktree_row,
            )
            .optional()?;
        if wt.is_some() {
            conn.execute("DELETE FROM worktrees WHERE id = ?1", params![id])?;
        }
        Ok(wt)
    }
}

fn map_worktree_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorktreeInfo>
{
    Ok(WorktreeInfo {
        id: row.get(0)?,
        project_id: row.get(1)?,
        slug: row.get(2)?,
        branch: row.get(3)?,
        base_branch: row.get(4)?,
        path: row.get(5)?,
        is_dirty: false,
        allocated_port: row.get::<_, Option<i64>>(6)?.map(|p| p as u16),
        created_at: row.get(7)?,
    })
}
