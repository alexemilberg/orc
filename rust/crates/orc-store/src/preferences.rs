//! What the user set for the daemon, and for each project: one JSON object
//! each, whose fields `orc-daemon` knows (`preferences`).

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

/// The daemon's settings; `{}` until something is set.
pub fn daemon(conn: &Connection) -> Result<String> {
    Ok(conn
        .query_row(
            "SELECT settings FROM daemon_settings WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .context("read the daemon's settings")?
        .unwrap_or_else(|| "{}".into()))
}

pub fn set_daemon(conn: &Connection, settings: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO daemon_settings (id, settings) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET settings = excluded.settings",
        [settings],
    )
    .context("save the daemon's settings")?;
    Ok(())
}

/// A project's settings, archived or not; `None` for an unknown project.
pub fn project(conn: &Connection, id: &str) -> Result<Option<String>> {
    conn.query_row("SELECT settings FROM projects WHERE id = ?1", [id], |r| {
        r.get(0)
    })
    .optional()
    .context("read the project's settings")
}

/// Saves an active project's settings. `false` when there is no such project.
pub fn set_project(conn: &Connection, id: &str, settings: &str) -> Result<bool> {
    let changed = conn
        .execute(
            "UPDATE projects SET settings = ?2 WHERE id = ?1 AND archived_at IS NULL",
            params![id, settings],
        )
        .context("save the project's settings")?;
    Ok(changed > 0)
}
