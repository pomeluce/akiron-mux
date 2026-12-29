//! SQLite WAL configuration and idempotent schema migrations (versions 1..=9).

use super::{DaemonStorage, StorageResult};

impl DaemonStorage
{
    pub(super) fn configure_and_migrate(&self) -> StorageResult<()>
    {
        let conn = self.lock()?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;

        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TEXT NOT NULL
            );",
        )?;

        let current_version: i64 = conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |row| row.get(0)).unwrap_or(0);

        if current_version < 1 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                CREATE TABLE IF NOT EXISTS session_groups (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    collapsed INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS projects (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    root_path TEXT NOT NULL UNIQUE,
                    alias TEXT,
                    pinned INTEGER NOT NULL DEFAULT 0,
                    default_branch TEXT,
                    setup_hook TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS worktrees (
                    id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                    slug TEXT NOT NULL,
                    branch TEXT NOT NULL,
                    base_branch TEXT NOT NULL,
                    path TEXT NOT NULL UNIQUE,
                    allocated_port INTEGER,
                    created_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS thread_metadata (
                    id TEXT PRIMARY KEY,
                    host_id TEXT NOT NULL,
                    agent TEXT NOT NULL,
                    native_session_id TEXT,
                    title TEXT NOT NULL,
                    cwd TEXT NOT NULL,
                    space TEXT NOT NULL,
                    group_id TEXT REFERENCES session_groups(id) ON DELETE SET NULL,
                    project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
                    worktree_id TEXT REFERENCES worktrees(id) ON DELETE SET NULL,
                    pinned INTEGER NOT NULL DEFAULT 0,
                    archived INTEGER NOT NULL DEFAULT 0,
                    read_only_history INTEGER NOT NULL DEFAULT 0,
                    model TEXT,
                    reasoning_effort TEXT,
                    updated_at TEXT NOT NULL,
                    UNIQUE(host_id, agent, native_session_id)
                );
                CREATE TABLE IF NOT EXISTS thread_turns (
                    turn_id TEXT PRIMARY KEY,
                    thread_id TEXT NOT NULL REFERENCES thread_metadata(id) ON DELETE CASCADE,
                    seq_order INTEGER NOT NULL,
                    status TEXT NOT NULL,
                    started_at TEXT NOT NULL,
                    completed_at TEXT,
                    items_json TEXT NOT NULL,
                    error TEXT
                );
                CREATE INDEX IF NOT EXISTS idx_thread_turns_thread ON thread_turns(thread_id, seq_order);
                CREATE TABLE IF NOT EXISTS native_history_index (
                    host_id TEXT NOT NULL,
                    agent TEXT NOT NULL,
                    native_session_id TEXT NOT NULL,
                    source_path TEXT NOT NULL,
                    mtime_ns INTEGER NOT NULL,
                    size_bytes INTEGER NOT NULL,
                    title TEXT NOT NULL,
                    cwd TEXT NOT NULL,
                    preview TEXT NOT NULL DEFAULT '',
                    subagent_count INTEGER NOT NULL DEFAULT 0,
                    updated_at TEXT NOT NULL,
                    PRIMARY KEY (host_id, agent, native_session_id)
                );
                CREATE TABLE IF NOT EXISTS hidden_native_sessions (
                    host_id TEXT NOT NULL,
                    agent TEXT NOT NULL,
                    native_session_id TEXT NOT NULL,
                    hidden_at TEXT NOT NULL,
                    PRIMARY KEY (host_id, agent, native_session_id)
                );
                CREATE TABLE IF NOT EXISTS settings (
                    key TEXT PRIMARY KEY,
                    value_json TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                INSERT INTO schema_migrations (version, applied_at) VALUES (1, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 2 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                CREATE TABLE IF NOT EXISTS workflow_templates (
                    id TEXT PRIMARY KEY,
                    json_data TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS workflow_runs (
                    id TEXT PRIMARY KEY,
                    json_data TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS scheduled_tasks (
                    id TEXT PRIMARY KEY,
                    json_data TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS schedule_runs (
                    id TEXT PRIMARY KEY,
                    task_id TEXT NOT NULL,
                    json_data TEXT NOT NULL,
                    triggered_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS authorized_devices (
                    device_id TEXT PRIMARY KEY,
                    device_name TEXT NOT NULL,
                    device_platform TEXT NOT NULL,
                    device_static_pubkey TEXT NOT NULL UNIQUE,
                    paired_at TEXT NOT NULL,
                    last_seen_at TEXT,
                    push_token TEXT,
                    push_enc_key_b64 TEXT
                );
                INSERT INTO schema_migrations (version, applied_at) VALUES (2, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 3 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                ALTER TABLE thread_metadata ADD COLUMN permission_mode TEXT NOT NULL DEFAULT 'ask';
                CREATE TABLE IF NOT EXISTS provider_config_store (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    json_data TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS browser_extensions (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    version TEXT NOT NULL DEFAULT '',
                    path TEXT NOT NULL,
                    source_url TEXT,
                    enabled INTEGER NOT NULL DEFAULT 1,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS browser_passwords (
                    id TEXT PRIMARY KEY,
                    origin TEXT NOT NULL,
                    username TEXT NOT NULL,
                    secret_b64 TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS browser_contacts (
                    id TEXT PRIMARY KEY,
                    full_name TEXT NOT NULL DEFAULT '',
                    email TEXT NOT NULL DEFAULT '',
                    phone TEXT NOT NULL DEFAULT '',
                    address TEXT NOT NULL DEFAULT '',
                    updated_at TEXT NOT NULL
                );
                INSERT INTO schema_migrations (version, applied_at) VALUES (3, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 4 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                ALTER TABLE native_history_index ADD COLUMN model TEXT;
                ALTER TABLE native_history_index ADD COLUMN reasoning_effort TEXT;
                INSERT INTO schema_migrations (version, applied_at) VALUES (4, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 5 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                ALTER TABLE thread_metadata ADD COLUMN title_locked INTEGER NOT NULL DEFAULT 0;
                INSERT INTO schema_migrations (version, applied_at) VALUES (5, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 6 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                ALTER TABLE thread_metadata ADD COLUMN context_usage_json TEXT;
                INSERT INTO schema_migrations (version, applied_at) VALUES (6, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 7 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                DROP TABLE IF EXISTS workflow_templates;
                DROP TABLE IF EXISTS workflow_runs;
                INSERT INTO schema_migrations (version, applied_at) VALUES (7, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 8 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                ALTER TABLE native_history_index ADD COLUMN native_archived INTEGER;
                INSERT INTO schema_migrations (version, applied_at) VALUES (8, datetime('now'));
                COMMIT;",
            )?;
        }

        if current_version < 9 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                ALTER TABLE thread_turns ADD COLUMN parent_turn_id TEXT;
                ALTER TABLE thread_turns ADD COLUMN branch_id TEXT;
                CREATE INDEX IF NOT EXISTS idx_thread_turns_parent ON thread_turns(thread_id, parent_turn_id, seq_order);
                CREATE TABLE IF NOT EXISTS thread_branch_selections (
                    thread_id TEXT NOT NULL REFERENCES thread_metadata(id) ON DELETE CASCADE,
                    parent_key TEXT NOT NULL,
                    selected_turn_id TEXT NOT NULL,
                    PRIMARY KEY (thread_id, parent_key)
                );
                CREATE TABLE IF NOT EXISTS thread_branches (
                    thread_id TEXT NOT NULL REFERENCES thread_metadata(id) ON DELETE CASCADE,
                    branch_id TEXT NOT NULL,
                    native_session_id TEXT,
                    created_at TEXT NOT NULL,
                    PRIMARY KEY (thread_id, branch_id)
                );
                INSERT INTO schema_migrations (version, applied_at) VALUES (9, datetime('now'));
                COMMIT;",
            )?;
        }

        Ok(())
    }
}
