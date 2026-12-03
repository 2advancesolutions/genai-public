//! SQLite: the source of truth for profiles, layouts (slots), images and the activity log.

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS profiles (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  role TEXT NOT NULL DEFAULT 'user',
  created_at INTEGER NOT NULL,
  last_used_at INTEGER,
  last_desktop INTEGER
);
-- One row per browser window in a profile's layout. Position and size are fractions of the
-- main screen, so a layout fits a different screen (or a PC) without breaking.
CREATE TABLE IF NOT EXISTS slots (
  profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
  number INTEGER NOT NULL,
  desktop INTEGER NOT NULL,
  x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
  urls TEXT NOT NULL DEFAULT '[]',
  image TEXT,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (profile_id, number)
);
CREATE TABLE IF NOT EXISTS images (
  profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
  sha TEXT NOT NULL,
  file_name TEXT,
  ext TEXT NOT NULL,
  width INTEGER, height INTEGER,
  uploaded_at INTEGER NOT NULL,
  PRIMARY KEY (profile_id, sha)
);
CREATE TABLE IF NOT EXISTS sessions (
  id INTEGER PRIMARY KEY,
  profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
  started_at INTEGER NOT NULL,
  ended_at INTEGER
);
-- Everything that happens, for the time tracking and pattern learning that come next.
CREATE TABLE IF NOT EXISTS events (
  id INTEGER PRIMARY KEY,
  profile_id INTEGER,
  ts INTEGER NOT NULL,
  kind TEXT NOT NULL,
  data TEXT
);
CREATE INDEX IF NOT EXISTS events_profile_ts ON events(profile_id, ts);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- One row per browser window every few seconds while a profile is open: what it showed,
-- whether it was the window in front (focused), and whether the person was using the computer (active).
CREATE TABLE IF NOT EXISTS activity (
  id INTEGER PRIMARY KEY,
  profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
  session_id INTEGER,
  ts INTEGER NOT NULL,
  seconds REAL NOT NULL,
  browser INTEGER,
  desktop INTEGER,
  host TEXT,
  url TEXT,
  title TEXT,
  focused INTEGER NOT NULL DEFAULT 0,
  active INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS activity_profile_ts ON activity(profile_id, ts);
-- Pages visited in the profile's own Chrome, read from Chrome's history.
CREATE TABLE IF NOT EXISTS history (
  profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
  visited_at INTEGER NOT NULL,
  url TEXT NOT NULL,
  host TEXT NOT NULL,
  title TEXT,
  seconds REAL NOT NULL DEFAULT 0,
  PRIMARY KEY (profile_id, visited_at, url)
);
-- The learning memory: each row is a piece of text about a person and its vector.
CREATE TABLE IF NOT EXISTS memories (
  id INTEGER PRIMARY KEY,
  profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  key TEXT NOT NULL,
  label TEXT NOT NULL,
  text TEXT NOT NULL,
  weight REAL NOT NULL DEFAULT 1,
  vector BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE (profile_id, kind, key)
);
-- Routines the Observer finds and ranks (k-ranking), and what the person decided about them.
-- status: watching → ready (ask at next login) → active (the agent does it at every login),
-- or dismissed / never.
CREATE TABLE IF NOT EXISTS routines (
  id INTEGER PRIMARY KEY,
  profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  key TEXT NOT NULL,
  label TEXT NOT NULL,
  url TEXT NOT NULL,
  support INTEGER NOT NULL DEFAULT 0,
  sessions INTEGER NOT NULL DEFAULT 0,
  confidence REAL NOT NULL DEFAULT 0,
  score REAL NOT NULL DEFAULT 0,
  rank INTEGER,
  status TEXT NOT NULL DEFAULT 'watching',
  browser INTEGER,
  auto_runs INTEGER NOT NULL DEFAULT 0,
  last_seen INTEGER,
  snooze_until INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE (profile_id, kind, key)
);
-- Everything an agent proposed or did, and the person's answer.
CREATE TABLE IF NOT EXISTS agent_actions (
  id INTEGER PRIMARY KEY,
  profile_id INTEGER,
  agent TEXT NOT NULL,
  tool TEXT NOT NULL,
  args TEXT NOT NULL,
  why TEXT,
  status TEXT NOT NULL,
  result TEXT,
  image TEXT,
  path TEXT,
  thread TEXT,
  routine_id INTEGER,
  created_at INTEGER NOT NULL,
  decided_at INTEGER
);
CREATE INDEX IF NOT EXISTS agent_actions_profile ON agent_actions(profile_id, created_at);
"#;

/// Columns added after the first release; added to older databases on open.
const MIGRATIONS: &[(&str, &str, &str)] = &[
    ("profiles", "security_level", "INTEGER"),
    ("sessions", "summary", "TEXT"),
    ("sessions", "reflected_at", "INTEGER"),
];

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub browser_count: i64,
    pub desktop_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub number: i64,
    pub desktop: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub urls: Vec<String>,
    pub image: Option<String>,
}

impl Slot {
    /// Same layout, ignoring tiny position differences.
    pub fn same_as(&self, other: &Slot) -> bool {
        let close = |a: f64, b: f64| (a - b).abs() < 0.006;
        self.number == other.number
            && self.desktop == other.desktop
            && self.urls == other.urls
            && self.image == other.image
            && close(self.x, other.x)
            && close(self.y, other.y)
            && close(self.w, other.w)
            && close(self.h, other.h)
    }
}

/// The starting layout for a new profile: two browsers side by side on Desktop 1 and on Desktop 2.
pub fn default_slots() -> Vec<Slot> {
    let mut v = vec![];
    for (i, (desktop, x)) in [(1, 0.0), (1, 0.5), (2, 0.0), (2, 0.5)].iter().enumerate() {
        v.push(Slot { number: i as i64 + 1, desktop: *desktop, x: *x, y: 0.0, w: 0.5, h: 1.0, urls: vec![], image: None });
    }
    v
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        for (table, column, kind) in MIGRATIONS {
            let has: bool = conn
                .prepare(&format!("PRAGMA table_info({table})"))?
                .query_map([], |r| r.get::<_, String>(1))?
                .filter_map(|c| c.ok())
                .any(|c| c == *column);
            if !has {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
            }
        }
        let db = Db { conn };
        if db.profiles()?.is_empty() {
            db.create_profile("admin", "admin")?;
        }
        db.close_dangling_sessions()?;
        Ok(db)
    }

    /// Direct access for the tracking and learning modules, which are mostly SQL.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn set_security_level(&self, id: i64, level: i64) -> Result<()> {
        if !(1..=3).contains(&level) {
            bail!("Security level is 1, 2 or 3.");
        }
        self.conn.execute("UPDATE profiles SET security_level = ?1 WHERE id = ?2", params![level, id])?;
        self.log(Some(id), "security_changed", serde_json::json!({ "level": level }))?;
        Ok(())
    }

    /// 3 = admin (full access), 2 = standard, 1 = restricted. Admins default to 3, users to 2.
    pub fn security_level(&self, id: i64) -> i64 {
        self.conn
            .query_row(
                "SELECT COALESCE(security_level, CASE role WHEN 'admin' THEN 3 ELSE 2 END) FROM profiles WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap_or(2)
    }

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let mut st = self.conn.prepare(
            "SELECT p.id, p.name, p.role, p.created_at, p.last_used_at,
                    (SELECT COUNT(*) FROM slots s WHERE s.profile_id = p.id),
                    (SELECT COUNT(DISTINCT desktop) FROM slots s WHERE s.profile_id = p.id)
             FROM profiles p ORDER BY (p.role = 'admin') DESC, p.created_at",
        )?;
        let rows = st.query_map([], |r| {
            Ok(Profile {
                id: r.get(0)?,
                name: r.get(1)?,
                role: r.get(2)?,
                created_at: r.get(3)?,
                last_used_at: r.get(4)?,
                browser_count: r.get(5)?,
                desktop_count: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn profile(&self, id: i64) -> Result<Profile> {
        match self.profiles()?.into_iter().find(|p| p.id == id) {
            Some(p) => Ok(p),
            None => bail!("That profile doesn't exist."),
        }
    }

    pub fn create_profile(&self, name: &str, role: &str) -> Result<Profile> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            bail!("Give the profile a name of 1 to 40 characters.");
        }
        let role = if role == "admin" { "admin" } else { "user" };
        let exists: Option<i64> =
            self.conn.query_row("SELECT id FROM profiles WHERE name = ?1", [name], |r| r.get(0)).optional()?;
        if exists.is_some() {
            bail!("There is already a profile called {name}.");
        }
        self.conn.execute("INSERT INTO profiles (name, role, created_at) VALUES (?1, ?2, ?3)", params![name, role, now()])?;
        let id = self.conn.last_insert_rowid();
        self.replace_slots(id, &default_slots())?;
        self.log(Some(id), "profile_created", serde_json::json!({ "name": name, "role": role }))?;
        self.profile(id)
    }

    pub fn delete_profile(&self, id: i64) -> Result<()> {
        let p = self.profile(id)?;
        if p.role == "admin" {
            let admins: i64 = self.conn.query_row("SELECT COUNT(*) FROM profiles WHERE role = 'admin'", [], |r| r.get(0))?;
            if admins <= 1 {
                bail!("This is the only admin profile, so it can't be deleted.");
            }
        }
        self.conn.execute("DELETE FROM profiles WHERE id = ?1", [id])?;
        self.log(None, "profile_deleted", serde_json::json!({ "id": id, "name": p.name }))?;
        Ok(())
    }

    pub fn touch_profile(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE profiles SET last_used_at = ?1 WHERE id = ?2", params![now(), id])?;
        Ok(())
    }

    pub fn set_last_desktop(&self, id: i64, desktop: Option<usize>) -> Result<()> {
        self.conn.execute("UPDATE profiles SET last_desktop = ?1 WHERE id = ?2", params![desktop.map(|d| d as i64), id])?;
        Ok(())
    }

    pub fn last_desktop(&self, id: i64) -> Option<i64> {
        self.conn.query_row("SELECT last_desktop FROM profiles WHERE id = ?1", [id], |r| r.get(0)).ok().flatten()
    }

    pub fn slots(&self, profile: i64) -> Result<Vec<Slot>> {
        let mut st = self.conn.prepare(
            "SELECT number, desktop, x, y, w, h, urls, image FROM slots WHERE profile_id = ?1 ORDER BY number",
        )?;
        let rows = st.query_map([profile], |r| {
            let urls: String = r.get(6)?;
            Ok(Slot {
                number: r.get(0)?,
                desktop: r.get(1)?,
                x: r.get(2)?,
                y: r.get(3)?,
                w: r.get(4)?,
                h: r.get(5)?,
                urls: serde_json::from_str(&urls).unwrap_or_default(),
                image: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn replace_slots(&self, profile: i64, slots: &[Slot]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM slots WHERE profile_id = ?1", [profile])?;
        for s in slots {
            tx.execute(
                "INSERT INTO slots (profile_id, number, desktop, x, y, w, h, urls, image, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![profile, s.number, s.desktop, s.x, s.y, s.w, s.h, serde_json::to_string(&s.urls)?, s.image, now()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn add_image(&self, profile: i64, sha: &str, file_name: &str, ext: &str, w: u32, h: u32) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO images (profile_id, sha, file_name, ext, width, height, uploaded_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![profile, sha, file_name, ext, w, h, now()],
        )?;
        Ok(())
    }

    /// Sessions left open because GENIQ was force-quit or crashed: end each one at the last
    /// thing that happened in it (a tracking sample or a logged event), or at its start.
    fn close_dangling_sessions(&self) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET ended_at = MAX(started_at, COALESCE(
               (SELECT MAX(ts) FROM activity a WHERE a.session_id = sessions.id),
               (SELECT MAX(e.ts) FROM events e WHERE e.profile_id = sessions.profile_id AND e.ts >= sessions.started_at
                  AND e.ts < COALESCE((SELECT MIN(s2.started_at) FROM sessions s2
                                        WHERE s2.profile_id = sessions.profile_id AND s2.started_at > sessions.started_at), 9223372036854775807)),
               started_at))
             WHERE ended_at IS NULL",
            [],
        )?;
        Ok(())
    }

    pub fn start_session(&self, profile: i64) -> Result<i64> {
        self.conn.execute("INSERT INTO sessions (profile_id, started_at) VALUES (?1, ?2)", params![profile, now()])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn end_session(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE sessions SET ended_at = ?1 WHERE id = ?2", params![now(), id])?;
        Ok(())
    }

    pub fn log(&self, profile: Option<i64>, kind: &str, data: Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO events (profile_id, ts, kind, data) VALUES (?1, ?2, ?3, ?4)",
            params![profile, now(), kind, data.to_string()],
        )?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
