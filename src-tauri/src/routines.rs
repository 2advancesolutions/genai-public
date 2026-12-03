//! The Observer's routine finder.
//!
//! A "login routine" is a site the person opens within the first 15 minutes after picking their
//! profile, login after login (for example bestbuy.com). For each site the Observer counts:
//! - support: how many of the last 30 logins included it,
//! - confidence: support ÷ logins,
//! - recency: the same share, but recent logins count more (each older login counts 7% less),
//! - score = recency × ln(1 + support).
//! Sites are ranked by score and the top k (5) are kept: that's the k-ranking.
//! When a routine reaches the threshold (default 10 logins, at least 60% of them) it becomes
//! "ready": at the next login the Observer asks whether an agent should do it every time.

use crate::db::{Db, now};
use crate::track::{host_of, is_internal};
use anyhow::{Result, bail};
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

pub const LOGIN_WINDOW: i64 = 15 * 60;
pub const TOP_K: usize = 5;
pub const MIN_CONFIDENCE: f64 = 0.6;
const LOOKBACK: i64 = 30;
const DECAY: f64 = 0.93;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: i64,
    pub kind: String,
    pub key: String,
    pub label: String,
    pub url: String,
    pub support: i64,
    pub sessions: i64,
    pub confidence: f64,
    pub score: f64,
    pub rank: Option<i64>,
    pub status: String,
    pub browser: Option<i64>,
    pub auto_runs: i64,
    pub last_seen: Option<i64>,
    pub threshold: i64,
}

/// How many logins before the Observer suggests a routine (3, 5 or 10; default 10).
pub fn threshold(db: &Db) -> i64 {
    db.setting("routine_threshold").and_then(|v| v.parse().ok()).filter(|v: &i64| (2..=50).contains(v)).unwrap_or(10)
}

pub fn set_threshold(db: &Db, n: i64) -> Result<()> {
    if !(2..=50).contains(&n) {
        bail!("Pick between 2 and 50 logins.");
    }
    db.set_setting("routine_threshold", &n.to_string())
}

struct Seen {
    sessions: Vec<usize>,
    urls: HashMap<String, usize>,
    browsers: HashMap<i64, usize>,
    last: i64,
}

/// Recount login routines for a profile, re-rank them, and update their status.
pub fn detect(db: &Db, profile: i64, current: Option<i64>) -> Result<Vec<Routine>> {
    let c = db.conn();
    let mut st = c.prepare(
        "SELECT id, started_at FROM sessions WHERE profile_id = ?1 AND id <> ?2 ORDER BY started_at DESC LIMIT ?3",
    )?;
    let logins: Vec<(i64, i64)> = st
        .query_map(params![profile, current.unwrap_or(-1), LOOKBACK], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(|r| r.ok())
        .collect();
    let n = logins.len();
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for (i, (_, start)) in logins.iter().enumerate() {
        let end = start + LOGIN_WINDOW;
        let mut here: HashSet<String> = HashSet::new();
        let mut h = c.prepare("SELECT url, host, visited_at FROM history WHERE profile_id = ?1 AND visited_at BETWEEN ?2 AND ?3")?;
        let visits: Vec<(String, String, i64)> =
            h.query_map(params![profile, start, end], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.filter_map(|r| r.ok()).collect();
        let mut a = c.prepare(
            "SELECT url, browser, ts FROM activity WHERE profile_id = ?1 AND focused = 1 AND ts BETWEEN ?2 AND ?3",
        )?;
        let samples: Vec<(Option<String>, Option<i64>, i64)> =
            a.query_map(params![profile, start, end], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.filter_map(|r| r.ok()).collect();
        let mut note = |url: &str, browser: Option<i64>, ts: i64, here: &mut HashSet<String>| {
            let host = host_of(url);
            if is_internal(&host) || !url.starts_with("http") {
                return;
            }
            let e = seen.entry(host.clone()).or_insert_with(|| Seen { sessions: vec![], urls: HashMap::new(), browsers: HashMap::new(), last: 0 });
            if here.insert(host) {
                e.sessions.push(i);
            }
            *e.urls.entry(url.to_string()).or_default() += 1;
            if let Some(b) = browser {
                *e.browsers.entry(b).or_default() += 1;
            }
            e.last = e.last.max(ts);
        };
        for (url, _, ts) in &visits {
            note(url, None, *ts, &mut here);
        }
        for (url, b, ts) in &samples {
            if let Some(u) = url {
                note(u, *b, *ts, &mut here);
            }
        }
    }

    let total_weight: f64 = (0..n).map(|i| DECAY.powi(i as i32)).sum::<f64>().max(1e-9);
    let mut ranked: Vec<(String, i64, f64, f64, String, Option<i64>, i64)> = seen
        .into_iter()
        .filter(|(_, s)| s.sessions.len() >= 2)
        .map(|(host, s)| {
            let support = s.sessions.len() as i64;
            let confidence = support as f64 / n.max(1) as f64;
            let recency = s.sessions.iter().map(|i| DECAY.powi(*i as i32)).sum::<f64>() / total_weight;
            let score = recency * (1.0 + support as f64).ln();
            // The address to open: the one used most, preferring the shortest (usually the home page).
            let url = s
                .urls
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.len().cmp(&a.0.len())))
                .map(|(u, _)| u.clone())
                .unwrap_or_else(|| format!("https://{host}"));
            let browser = s.browsers.iter().max_by_key(|(_, c)| **c).map(|(b, _)| *b);
            (host, support, confidence, score, url, browser, s.last)
        })
        .collect();
    ranked.sort_by(|a, b| b.3.total_cmp(&a.3));
    ranked.truncate(TOP_K);

    let need = threshold(db);
    let ts = now();
    let tx = c.unchecked_transaction()?;
    tx.execute("UPDATE routines SET rank = NULL WHERE profile_id = ?1 AND kind = 'login'", [profile])?;
    for (rank, (host, support, confidence, score, url, browser, last)) in ranked.iter().enumerate() {
        tx.execute(
            "INSERT INTO routines (profile_id, kind, key, label, url, support, sessions, confidence, score, rank, browser, last_seen, created_at, updated_at)
             VALUES (?1, 'login', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)
             ON CONFLICT(profile_id, kind, key) DO UPDATE SET
               url = excluded.url, support = excluded.support, sessions = excluded.sessions, confidence = excluded.confidence,
               score = excluded.score, rank = excluded.rank, browser = COALESCE(excluded.browser, routines.browser),
               last_seen = excluded.last_seen, updated_at = excluded.updated_at",
            params![profile, host, format!("Opens {host} after logging in"), url, support, n as i64, confidence, score, rank as i64 + 1, browser, last, ts],
        )?;
    }
    // Promote or demote against the threshold (never touches active, dismissed or never).
    tx.execute(
        "UPDATE routines SET status = 'ready' WHERE profile_id = ?1 AND kind = 'login' AND status = 'watching'
           AND support >= ?2 AND confidence >= ?3",
        params![profile, need, MIN_CONFIDENCE],
    )?;
    tx.execute(
        "UPDATE routines SET status = 'watching' WHERE profile_id = ?1 AND kind = 'login' AND status = 'ready'
           AND (support < ?2 OR confidence < ?3)",
        params![profile, need, MIN_CONFIDENCE],
    )?;
    tx.commit()?;
    list(db, profile)
}

/// The ranked routines plus any the person automated or turned down.
pub fn list(db: &Db, profile: i64) -> Result<Vec<Routine>> {
    let need = threshold(db);
    let mut st = db.conn().prepare(
        "SELECT id, kind, key, label, url, support, sessions, confidence, score, rank, status, browser, auto_runs, last_seen
         FROM routines WHERE profile_id = ?1 AND (rank IS NOT NULL OR status IN ('active', 'never'))
         ORDER BY (status = 'active') DESC, COALESCE(rank, 99), score DESC",
    )?;
    let rows = st.query_map([profile], |r| {
        Ok(Routine {
            id: r.get(0)?,
            kind: r.get(1)?,
            key: r.get(2)?,
            label: r.get(3)?,
            url: r.get(4)?,
            support: r.get(5)?,
            sessions: r.get(6)?,
            confidence: r.get(7)?,
            score: r.get(8)?,
            rank: r.get(9)?,
            status: r.get(10)?,
            browser: r.get(11)?,
            auto_runs: r.get(12)?,
            last_seen: r.get(13)?,
            threshold: need,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn get(db: &Db, id: i64) -> Result<Routine> {
    let profile: i64 = db.conn().query_row("SELECT profile_id FROM routines WHERE id = ?1", [id], |r| r.get(0))?;
    list(db, profile)?.into_iter().find(|r| r.id == id).ok_or_else(|| anyhow::anyhow!("That routine is gone."))
}

/// Ready routines the Observer should ask about now (not snoozed).
pub fn to_propose(db: &Db, profile: i64) -> Result<Vec<Routine>> {
    let snoozed: HashSet<i64> = {
        let mut st = db.conn().prepare("SELECT id FROM routines WHERE profile_id = ?1 AND snooze_until > ?2")?;
        st.query_map(params![profile, now()], |r| r.get(0))?.filter_map(|r| r.ok()).collect()
    };
    Ok(list(db, profile)?.into_iter().filter(|r| r.status == "ready" && !snoozed.contains(&r.id)).collect())
}

pub fn active(db: &Db, profile: i64) -> Result<Vec<Routine>> {
    Ok(list(db, profile)?.into_iter().filter(|r| r.status == "active").collect())
}

/// The person's answer: "always" (automate), "once" (just now, ask again next time),
/// "later" (ask again tomorrow), "never", or "stop" (turn an automation off).
pub fn decide(db: &Db, id: i64, decision: &str) -> Result<Routine> {
    let c = db.conn();
    match decision {
        "always" => c.execute("UPDATE routines SET status = 'active', updated_at = ?2 WHERE id = ?1", params![id, now()])?,
        "once" => c.execute("UPDATE routines SET snooze_until = ?2 WHERE id = ?1", params![id, now() + 3600])?,
        "later" => c.execute("UPDATE routines SET snooze_until = ?2 WHERE id = ?1", params![id, now() + 86400])?,
        "never" => c.execute("UPDATE routines SET status = 'never', updated_at = ?2 WHERE id = ?1", params![id, now()])?,
        "stop" | "watch" => c.execute("UPDATE routines SET status = 'watching', updated_at = ?2 WHERE id = ?1", params![id, now()])?,
        other => bail!("Unknown choice: {other}"),
    };
    let r = get(db, id)?;
    let profile: i64 = c.query_row("SELECT profile_id FROM routines WHERE id = ?1", [id], |row| row.get(0))?;
    db.log(Some(profile), "routine_decision", serde_json::json!({ "routine": id, "site": r.key, "decision": decision }))?;
    Ok(r)
}

pub fn count_run(db: &Db, id: i64) -> Result<()> {
    db.conn().execute("UPDATE routines SET auto_runs = auto_runs + 1 WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 logins; bestbuy.com is opened right after 10 of them, news.com after 3.
    #[test]
    fn finds_and_ranks_the_login_routine() {
        let path = std::env::temp_dir().join(format!("geniq-routines-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(&path).unwrap();
        let p = db.profiles().unwrap()[0].id;
        let base = now() - 30 * 86400;
        for i in 0..12i64 {
            let start = base + i * 86400;
            db.conn().execute("INSERT INTO sessions (profile_id, started_at, ended_at) VALUES (?1, ?2, ?3)", params![p, start, start + 3600]).unwrap();
            if i % 6 != 0 {
                db.conn()
                    .execute(
                        "INSERT INTO history (profile_id, visited_at, url, host, title) VALUES (?1, ?2, 'https://www.bestbuy.com/', 'bestbuy.com', 'Best Buy')",
                        params![p, start + 120],
                    )
                    .unwrap();
            }
            if i < 3 {
                db.conn()
                    .execute(
                        "INSERT INTO history (profile_id, visited_at, url, host, title) VALUES (?1, ?2, 'https://news.com/', 'news.com', 'News')",
                        params![p, start + 200],
                    )
                    .unwrap();
            }
        }
        let list = detect(&db, p, None).unwrap();
        let top = &list[0];
        assert_eq!(top.key, "bestbuy.com");
        assert_eq!(top.support, 10);
        assert_eq!(top.rank, Some(1));
        assert_eq!(top.status, "ready", "10 of 12 logins reaches the default threshold");
        assert_eq!(top.url, "https://www.bestbuy.com/");
        assert_eq!(list[1].key, "news.com");
        assert_eq!(list[1].status, "watching");
        assert_eq!(to_propose(&db, p).unwrap().len(), 1);
        let r = decide(&db, top.id, "always").unwrap();
        assert_eq!(r.status, "active");
        assert!(to_propose(&db, p).unwrap().is_empty());
        assert_eq!(active(&db, p).unwrap().len(), 1);
        drop(db);
        let _ = std::fs::remove_file(&path);
    }
}
