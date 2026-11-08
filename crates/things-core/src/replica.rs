//! Local replica of the account, stored in SQLite.
//!
//! - `log`: every raw history item in server order, append-only. Lets the
//!   state be rebuilt locally whenever the fold logic changes.
//! - `objects`: the folded state, so startup doesn't replay the whole log.
//! - `meta`: sync cursor and bookkeeping. Never secrets.
//!
//! Each page is written in a single transaction (log rows, changed objects
//! and cursor together), so an interrupted sync resumes cleanly.

use std::{collections::HashSet, io::Write, path::Path};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};
use things_cloud::Page;

use crate::fold::{FoldReport, State, StoredObject, fold_item};

/// Bump when fold or canonicalization rules change; the state is then
/// rebuilt from the local log on next open, without re-downloading.
pub const FOLD_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    /// Index of the next history item to fetch (a count of items).
    pub next_start_index: i64,
    /// Server head index from the last page (`current-item-index`).
    pub head_index: Option<i64>,
}

pub struct Replica {
    conn: Connection,
    state: State,
    cursor: Cursor,
}

impl Replica {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS log (seq INTEGER PRIMARY KEY, item TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS objects (id TEXT PRIMARY KEY, entity TEXT NOT NULL, props TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        let mut replica = Replica { conn, state: State::new(), cursor: Cursor::default() };
        replica.cursor = Cursor {
            next_start_index: replica.meta_i64("next_start_index")?.unwrap_or(0),
            head_index: replica.meta_i64("head_index")?,
        };
        let fold_version = replica.meta_i64("fold_version")?;
        if fold_version != Some(FOLD_VERSION) {
            replica.refold()?;
        } else {
            replica.load_objects()?;
        }
        Ok(replica)
    }

    fn load_objects(&mut self) -> Result<()> {
        let mut stmt = self.conn.prepare("SELECT id, entity, props FROM objects")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?;
        let mut state = State::new();
        for row in rows {
            let (id, entity, props) = row?;
            let props: Map<String, Value> = serde_json::from_str(&props).unwrap_or_default();
            state.insert(id, StoredObject { entity, props });
        }
        self.state = state;
        Ok(())
    }

    /// Rebuilds the folded state from the local log.
    pub fn refold(&mut self) -> Result<FoldReport> {
        let mut state = State::new();
        let mut report = FoldReport::default();
        {
            let mut stmt = self.conn.prepare("SELECT item FROM log ORDER BY seq")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            for row in rows {
                let item: Value = serde_json::from_str(&row?).unwrap_or(Value::Null);
                let mut step = fold_item(&mut state, &item);
                // Don't accumulate change lists for a full rebuild.
                step.upserted.clear();
                step.deleted.clear();
                report.merge(step);
            }
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM objects", [])?;
        {
            let mut insert = tx.prepare("INSERT INTO objects (id, entity, props) VALUES (?1, ?2, ?3)")?;
            for (id, obj) in &state {
                insert.execute(params![id, obj.entity, Value::Object(obj.props.clone()).to_string()])?;
            }
        }
        set_meta(&tx, "fold_version", &FOLD_VERSION.to_string())?;
        tx.commit()?;
        self.state = state;
        Ok(report)
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Applies an item to the in-memory state only, so a pending write shows
    /// up immediately. Nothing is persisted: the real item arrives with the
    /// next pull, or `discard_local` throws the change away.
    pub fn apply_local(&mut self, item: &Value) {
        fold_item(&mut self.state, item);
    }

    /// Drops unsaved local changes by reloading the persisted state.
    pub fn discard_local(&mut self) -> Result<()> {
        self.load_objects()
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    pub fn log_len(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM log", [], |r| r.get(0))?)
    }

    /// Folds and stores one page fetched from `start_index`.
    pub fn apply_page(&mut self, start_index: i64, page: &Page) -> Result<FoldReport> {
        if start_index != self.cursor.next_start_index {
            bail!(
                "page starts at {start_index} but the replica expects {}",
                self.cursor.next_start_index
            );
        }
        let mut report = FoldReport::default();
        for item in &page.items {
            report.merge(fold_item(&mut self.state, item));
        }

        let next = start_index + page.items.len() as i64;
        let head = page.current_item_index.or(self.cursor.head_index);
        let tx = self.conn.transaction()?;
        {
            let mut insert_log = tx.prepare("INSERT OR REPLACE INTO log (seq, item) VALUES (?1, ?2)")?;
            for (i, item) in page.items.iter().enumerate() {
                insert_log.execute(params![start_index + i as i64, item.to_string()])?;
            }
            let mut upsert = tx.prepare(
                "INSERT INTO objects (id, entity, props) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET entity = excluded.entity, props = excluded.props",
            )?;
            let mut delete = tx.prepare("DELETE FROM objects WHERE id = ?1")?;
            let mut seen = HashSet::new();
            for id in report.upserted.iter().chain(report.deleted.iter()) {
                if !seen.insert(id.as_str()) {
                    continue;
                }
                match self.state.get(id) {
                    Some(obj) => {
                        upsert.execute(params![id, obj.entity, Value::Object(obj.props.clone()).to_string()])?;
                    }
                    None => {
                        delete.execute(params![id])?;
                    }
                }
            }
        }
        set_meta(&tx, "next_start_index", &next.to_string())?;
        if let Some(head) = head {
            set_meta(&tx, "head_index", &head.to_string())?;
        }
        set_meta(&tx, "fold_version", &FOLD_VERSION.to_string())?;
        tx.commit()?;
        self.cursor = Cursor { next_start_index: next, head_index: head };
        Ok(report)
    }

    /// The account this replica belongs to.
    pub fn account(&self) -> Result<Option<String>> {
        self.meta("account")
    }

    /// Binds the replica to an account; switching accounts wipes it.
    pub fn set_account(&mut self, email: &str) -> Result<()> {
        let email = email.trim().to_lowercase();
        if let Some(current) = self.account()?
            && current != email
        {
            self.reset()?;
        }
        self.set_meta("account", &email)
    }

    /// Deletes all local data.
    pub fn reset(&mut self) -> Result<()> {
        self.conn.execute_batch("DELETE FROM log; DELETE FROM objects; DELETE FROM meta;")?;
        self.state.clear();
        self.cursor = Cursor::default();
        Ok(())
    }

    /// Writes the raw log as JSON lines (for local regression fixtures).
    pub fn export_log(&self, out: &mut dyn Write) -> Result<usize> {
        let mut stmt = self.conn.prepare("SELECT item FROM log ORDER BY seq")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut n = 0;
        for row in rows {
            writeln!(out, "{}", row?)?;
            n += 1;
        }
        Ok(n)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    fn meta_i64(&self, key: &str) -> Result<Option<i64>> {
        Ok(self.meta(key)?.and_then(|v| v.parse().ok()))
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        set_meta(&self.conn, key, value)
    }
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page(items: Vec<Value>, head: i64, end: i64, latest: i64) -> Page {
        Page {
            items,
            current_item_index: Some(head),
            end_total_content_size: end,
            latest_total_content_size: latest,
        }
    }

    #[test]
    fn pages_persist_and_reload() {
        let dir = std::env::temp_dir().join(format!("things-core-test-{}", std::process::id()));
        let path = dir.join("replica.db");
        let _ = std::fs::remove_file(&path);
        {
            let mut r = Replica::open(&path).unwrap();
            r.set_account("Me@Example.com").unwrap();
            r.apply_page(0, &page(vec![json!({"a1": {"t":0,"e":"Task7","p":{"tt":"one"}}})], 1, 10, 20)).unwrap();
            r.apply_page(1, &page(vec![json!({"a1": {"t":1,"e":"Task7","p":{"tt":"two"}}})], 2, 20, 20)).unwrap();
            assert!(r.apply_page(5, &page(vec![], 2, 20, 20)).is_err(), "gaps are rejected");
        }
        let r = Replica::open(&path).unwrap();
        assert_eq!(r.cursor(), Cursor { next_start_index: 2, head_index: Some(2) });
        assert_eq!(r.state()[&*things_cloud::ids::canonical_id("a1")].props["tt"], "two");
        assert_eq!(r.account().unwrap().as_deref(), Some("me@example.com"));
        assert_eq!(r.log_len().unwrap(), 2);
        drop(r);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refold_matches_incremental_state() {
        let mut r = Replica::open_in_memory().unwrap();
        r.apply_page(0, &page(vec![
            json!({"a1": {"t":0,"e":"Task7","p":{"tt":"one"}}}),
            json!({"b2": {"t":0,"e":"Area3","p":{"tt":"Home"}}}),
            json!({"a1": {"t":1,"p":{"ss":3}}}),
            json!({"b2": {"t":2}}),
        ], 4, 4, 4)).unwrap();
        let incremental = r.state().clone();
        r.refold().unwrap();
        assert_eq!(&incremental, r.state());
        assert!(!r.state().contains_key(&*things_cloud::ids::canonical_id("b2")));
        assert!(r.state().contains_key(&*things_cloud::ids::canonical_id("a1")));
    }

    #[test]
    fn switching_accounts_wipes_data() {
        let mut r = Replica::open_in_memory().unwrap();
        r.set_account("a@example.com").unwrap();
        r.apply_page(0, &page(vec![json!({"a1": {"t":0,"e":"Task7","p":{}}})], 1, 1, 1)).unwrap();
        r.set_account("A@example.com").unwrap();
        assert_eq!(r.state().len(), 1, "same account, different case");
        r.set_account("b@example.com").unwrap();
        assert!(r.state().is_empty());
        assert_eq!(r.cursor(), Cursor::default());
    }
}
