//! What GENIQ learns about each person, computed from real data only:
//! the activity samples (track.rs), the profile's own Chrome history, sessions, and the facts
//! Claude writes when it reflects on a session.
//!
//! - Memories: short texts about a person (a site they use, a page, a session, a habit, a fact),
//!   each turned into a 256-number vector (a local "hashing" embedding: words → buckets).
//! - Vector map: those vectors flattened to 2-D with PCA, grouped with k-means, nearest neighbours.
//! - Habits: "after site A, the next site is B" counts, and an honest accuracy score made by
//!   replaying history in order and checking each guess before learning from it.

use crate::db::{Db, now};
use crate::track::{host_of, is_internal};
use anyhow::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const DIM: usize = 256;
/// Two looks at a site more than this far apart are not one "next step".
const RUN_GAP: i64 = 30 * 60;

const STOP: &[&str] = &[
    "the", "and", "for", "with", "you", "your", "are", "was", "this", "that", "from", "have", "has", "not", "but",
    "all", "can", "com", "www", "http", "https", "html", "htm", "index", "org", "net", "new", "tab", "page", "of",
    "to", "in", "on", "at", "by", "an", "is", "it", "be", "or", "as", "io", "co", "app", "minutes", "minute", "min",
    "seconds", "hours", "hour", "front", "open", "visits", "visit", "session", "sessions", "mostly", "around",
    "usually", "after", "goes", "times", "time", "used", "most", "next", "spent", "browser", "desktop", "about",
    "into", "out", "who", "what", "when", "how", "why", "home", "sign", "login", "log",
];

// ---------------- text → vector ----------------

pub fn tokens(text: &str) -> Vec<String> {
    let stop: HashSet<&str> = STOP.iter().copied().collect();
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 2 && !t.chars().all(|c| c.is_ascii_digit()) && !stop.contains(t))
        .map(|t| t.to_string())
        .collect()
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Hashing embedding: each word lands in one of 256 buckets (with a +/- sign from the hash),
/// counts are damped with log, and the vector is scaled to length 1.
pub fn embed(text: &str) -> Vec<f32> {
    let mut v = vec![0f32; DIM];
    for t in tokens(text) {
        let h = fnv(t.as_bytes());
        let i = (h % DIM as u64) as usize;
        v[i] += if h >> 63 == 1 { -1.0 } else { 1.0 };
    }
    for x in v.iter_mut() {
        *x = x.signum() * (1.0 + x.abs()).ln();
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

// ---------------- time helpers (local time) ----------------

/// The computer's offset from UTC right now, in seconds.
pub fn utc_offset(db: &Db) -> i64 {
    db.conn()
        .query_row("SELECT CAST(strftime('%s','now','localtime') AS INTEGER) - CAST(strftime('%s','now') AS INTEGER)", [], |r| r.get(0))
        .unwrap_or(0)
}

/// Days since 1970-01-01 → (year, month, day).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn day_key(ts: i64, offset: i64) -> String {
    let (y, m, d) = civil((ts + offset).div_euclid(86400));
    format!("{y:04}-{m:02}-{d:02}")
}

fn clock(ts: i64, offset: i64) -> String {
    let secs = (ts + offset).rem_euclid(86400);
    let (h, m) = (secs / 3600, (secs % 3600) / 60);
    let (h12, ap) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{h12}:{m:02} {ap}")
}

/// "2026-12-02 10:41 PM" in local time.
pub fn now_text(db: &Db) -> String {
    let off = utc_offset(db);
    let day = (now() + off).div_euclid(86400);
    format!("{} {} {}", WEEKDAYS[day.rem_euclid(7) as usize], day_key(now(), off), clock(now(), off))
}

const WEEKDAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];

/// "today at 9:40 PM", "yesterday at …", "Monday at …", or "Nov 28 at …".
pub fn when(ts: i64, offset: i64) -> String {
    let day = (ts + offset).div_euclid(86400);
    let today = (now() + offset).div_euclid(86400);
    let t = clock(ts, offset);
    match today - day {
        0 => format!("today at {t}"),
        1 => format!("yesterday at {t}"),
        2..=6 => format!("{} at {t}", WEEKDAYS[day.rem_euclid(7) as usize]),
        _ => {
            let (_, m, d) = civil(day);
            let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("{} {d} at {t}", months[(m - 1) as usize])
        }
    }
}

pub fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as i64;
    if s < 60 {
        return format!("{s} sec");
    }
    let m = s / 60;
    if m < 60 {
        return format!("{m} min");
    }
    let (h, m) = (m / 60, m % 60);
    if m == 0 { format!("{h} h") } else { format!("{h} h {m} min") }
}

// ---------------- Chrome history ----------------

fn chrome_time_to_unix(t: i64) -> i64 {
    t / 1_000_000 - 11_644_473_600
}

/// Copy new visits from the profile's own Chrome history (Chrome keeps the file locked, so read a copy).
pub fn import_history(db: &Db, profile: i64, chrome_dir: &Path) -> Result<usize> {
    let src = chrome_dir.join("Default").join("History");
    if !src.exists() {
        return Ok(0);
    }
    let tmp = std::env::temp_dir().join(format!("deskmind-history-{profile}-{}.sqlite", std::process::id()));
    std::fs::copy(&src, &tmp)?;
    // Copy Chrome's journal too: if Chrome was mid-write, SQLite rolls the copy back to a clean state.
    let journal = chrome_dir.join("Default").join("History-journal");
    let tmp_journal = PathBuf::from(format!("{}-journal", tmp.display()));
    if journal.exists() {
        let _ = std::fs::copy(&journal, &tmp_journal);
    }
    let result = (|| -> Result<usize> {
        let h = Connection::open_with_flags(&tmp, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let mark_key = format!("history_mark:{profile}");
        let mark: i64 = db.setting(&mark_key).and_then(|m| m.parse().ok()).unwrap_or(0);
        let mut st = h.prepare(
            "SELECT v.visit_time, u.url, u.title, v.visit_duration FROM visits v JOIN urls u ON u.id = v.url
             WHERE v.visit_time > ?1 ORDER BY v.visit_time LIMIT 50000",
        )?;
        let rows: Vec<(i64, String, Option<String>, i64)> =
            st.query_map([mark], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.filter_map(|r| r.ok()).collect();
        let tx = db.conn().unchecked_transaction()?;
        let mut added = 0;
        let mut newest = mark;
        for (t, url, title, dur) in rows {
            newest = newest.max(t);
            let host = host_of(&url);
            if is_internal(&host) {
                continue;
            }
            added += tx.execute(
                "INSERT OR IGNORE INTO history (profile_id, visited_at, url, host, title, seconds) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![profile, chrome_time_to_unix(t), url, host, title, dur as f64 / 1_000_000.0],
            )?;
        }
        tx.commit()?;
        if newest > mark {
            db.set_setting(&mark_key, &newest.to_string())?;
        }
        Ok(added)
    })();
    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(&tmp_journal);
    result
}

// ---------------- the attention sequence, habits and accuracy ----------------

/// Where attention went, in order: each focused site from tracking plus each page visit from
/// Chrome history. GENIQ's own pages are left out; repeats in a row count once.
fn attention(db: &Db, profile: i64) -> Result<Vec<(i64, String)>> {
    let c = db.conn();
    let mut seq: Vec<(i64, String)> = vec![];
    let mut st = c.prepare("SELECT ts, host FROM activity WHERE profile_id = ?1 AND focused = 1 ORDER BY ts")?;
    seq.extend(st.query_map([profile], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?.filter_map(|r| r.ok()));
    let mut st = c.prepare("SELECT visited_at, host FROM history WHERE profile_id = ?1 ORDER BY visited_at")?;
    seq.extend(st.query_map([profile], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|r| r.ok()));
    seq.retain(|(_, h)| !h.is_empty() && !is_internal(h));
    seq.sort_by_key(|(t, _)| *t);
    seq.dedup_by(|b, a| a.1 == b.1 && b.0 - a.0 <= RUN_GAP);
    Ok(seq)
}

fn transitions_of(seq: &[(i64, String)]) -> Vec<(i64, String, String)> {
    seq.windows(2)
        .filter(|w| w[0].1 != w[1].1 && w[1].0 - w[0].0 <= RUN_GAP)
        .map(|w| (w[1].0, w[0].1.clone(), w[1].1.clone()))
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub from: String,
    pub to: String,
    pub count: u32,
    pub probability: f64,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Prediction {
    /// The last site this person used.
    pub last: Option<String>,
    /// What they'll most likely open next, with probabilities.
    pub next: Vec<(String, f64)>,
    /// Share of guesses that were right first time / in the top 3, by replaying history in order.
    pub hit1: Option<f64>,
    pub hit3: Option<f64>,
    pub evaluated: u32,
}

struct Habits {
    counts: HashMap<String, HashMap<String, u32>>,
    transitions: usize,
    prediction: Prediction,
    /// Per local day: (guesses, right in top 3).
    daily: BTreeMap<String, (u32, u32)>,
}

fn top_next(counts: &HashMap<String, u32>, n: usize) -> Vec<(String, u32)> {
    let mut v: Vec<(String, u32)> = counts.iter().map(|(k, c)| (k.clone(), *c)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.truncate(n);
    v
}

fn habits(db: &Db, profile: i64, offset: i64) -> Result<Habits> {
    let seq = attention(db, profile)?;
    let trans = transitions_of(&seq);
    let mut counts: HashMap<String, HashMap<String, u32>> = HashMap::new();
    let (mut eval, mut h1, mut h3) = (0u32, 0u32, 0u32);
    let mut daily: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for (ts, from, to) in &trans {
        // Guess first, using only what was learned before this moment; then learn.
        if let Some(c) = counts.get(from) {
            let guesses = top_next(c, 3);
            eval += 1;
            let hit3 = guesses.iter().any(|(g, _)| g == to);
            if guesses.first().is_some_and(|(g, _)| g == to) {
                h1 += 1;
            }
            if hit3 {
                h3 += 1;
            }
            let d = daily.entry(day_key(*ts, offset)).or_default();
            d.0 += 1;
            d.1 += hit3 as u32;
        }
        *counts.entry(from.clone()).or_default().entry(to.clone()).or_default() += 1;
    }
    let last = seq.last().map(|(_, h)| h.clone());
    let next = last
        .as_ref()
        .and_then(|l| counts.get(l))
        .map(|c| {
            let total: u32 = c.values().sum();
            top_next(c, 3).into_iter().map(|(h, n)| (h, n as f64 / total.max(1) as f64)).collect()
        })
        .unwrap_or_default();
    let rate = |hits: u32| (eval >= 5).then(|| hits as f64 / eval as f64);
    Ok(Habits {
        counts,
        transitions: trans.len(),
        prediction: Prediction { last, next, hit1: rate(h1), hit3: rate(h3), evaluated: eval },
        daily,
    })
}

fn top_transitions(h: &Habits, n: usize) -> Vec<Transition> {
    let mut list: Vec<Transition> = h
        .counts
        .iter()
        .flat_map(|(from, tos)| {
            let total: u32 = tos.values().sum();
            tos.iter().map(move |(to, c)| Transition {
                from: from.clone(),
                to: to.clone(),
                count: *c,
                probability: *c as f64 / total.max(1) as f64,
            })
        })
        .collect();
    list.sort_by(|a, b| b.count.cmp(&a.count).then(b.probability.total_cmp(&a.probability)));
    list.truncate(n);
    list
}

// ---------------- sites, sessions ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteStat {
    pub host: String,
    pub title: Option<String>,
    pub open: f64,
    pub focused: f64,
    pub active: f64,
    pub visits: i64,
    pub peak_hour: Option<i64>,
}

fn site_stats(db: &Db, profile: i64) -> Result<Vec<SiteStat>> {
    let c = db.conn();
    let mut map: HashMap<String, SiteStat> = HashMap::new();
    let blank = |h: &str| SiteStat { host: h.to_string(), title: None, open: 0.0, focused: 0.0, active: 0.0, visits: 0, peak_hour: None };
    let mut st = c.prepare(
        "SELECT host, SUM(seconds), SUM(CASE WHEN focused = 1 THEN seconds ELSE 0 END), SUM(CASE WHEN active = 1 THEN seconds ELSE 0 END)
         FROM activity WHERE profile_id = ?1 GROUP BY host",
    )?;
    for r in st.query_map([profile], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, f64>(3)?)))? {
        let (host, open, focused, active) = r?;
        let host = host.unwrap_or_default();
        if host.is_empty() || is_internal(&host) {
            continue;
        }
        let s = map.entry(host.clone()).or_insert_with(|| blank(&host));
        s.open += open;
        s.focused += focused;
        s.active += active;
    }
    let mut st = c.prepare("SELECT host, COUNT(*) FROM history WHERE profile_id = ?1 GROUP BY host")?;
    for r in st.query_map([profile], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (host, n) = r?;
        map.entry(host.clone()).or_insert_with(|| blank(&host)).visits += n;
    }
    // A title per site: the one seen most often.
    let mut st = c.prepare(
        "SELECT host, title FROM (
           SELECT host, title, COUNT(*) n FROM history WHERE profile_id = ?1 AND title <> '' GROUP BY host, title
           UNION ALL
           SELECT host, title, COUNT(*) n FROM activity WHERE profile_id = ?1 AND focused = 1 AND title <> '' GROUP BY host, title
         ) ORDER BY n DESC",
    )?;
    for r in st.query_map([profile], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (host, title) = r?;
        if let Some(s) = map.get_mut(&host) {
            if s.title.is_none() {
                s.title = Some(title);
            }
        }
    }
    // The hour of day each site is used most (focused time, or visits).
    let mut st = c.prepare(
        "SELECT host, h FROM (
           SELECT host, CAST(strftime('%H', ts, 'unixepoch', 'localtime') AS INTEGER) h, SUM(seconds) w
             FROM activity WHERE profile_id = ?1 AND focused = 1 GROUP BY host, h
           UNION ALL
           SELECT host, CAST(strftime('%H', visited_at, 'unixepoch', 'localtime') AS INTEGER) h, COUNT(*) * 30.0 w
             FROM history WHERE profile_id = ?1 GROUP BY host, h
         ) ORDER BY w DESC",
    )?;
    for r in st.query_map([profile], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (host, h) = r?;
        if let Some(s) = map.get_mut(&host) {
            if s.peak_hour.is_none() {
                s.peak_hour = Some(h);
            }
        }
    }
    let mut list: Vec<SiteStat> = map.into_values().collect();
    list.sort_by(|a, b| (b.focused + b.visits as f64 * 30.0).total_cmp(&(a.focused + a.visits as f64 * 30.0)));
    Ok(list)
}

fn hour_label(h: i64) -> String {
    match h {
        0 => "midnight".into(),
        12 => "noon".into(),
        1..=11 => format!("{h} AM"),
        _ => format!("{} PM", h - 12),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub id: i64,
    pub started_at: i64,
    pub ended_at: i64,
    pub seconds: f64,
    pub active: f64,
    pub top_hosts: Vec<(String, f64)>,
    pub summary: String,
    pub by_claude: bool,
    pub current: bool,
}

fn sessions(db: &Db, profile: i64, limit: usize, current: Option<i64>) -> Result<Vec<SessionView>> {
    let c = db.conn();
    let offset = utc_offset(db);
    let mut st = c.prepare(
        "SELECT s.id, s.started_at, s.ended_at, s.summary,
                (SELECT MAX(ts) FROM activity a WHERE a.session_id = s.id)
         FROM sessions s WHERE s.profile_id = ?1 ORDER BY s.started_at DESC LIMIT ?2",
    )?;
    let rows: Vec<(i64, i64, Option<i64>, Option<String>, Option<i64>)> = st
        .query_map(params![profile, limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .filter_map(|r| r.ok())
        .collect();
    let mut out = vec![];
    for (id, start, end, summary, last_ts) in rows {
        let is_current = current == Some(id);
        let end = if is_current { now() } else { end.or(last_ts).unwrap_or(start).max(start) };
        let mut st = c.prepare(
            "SELECT host, SUM(seconds) s FROM activity WHERE session_id = ?1 AND focused = 1 GROUP BY host ORDER BY s DESC",
        )?;
        let top: Vec<(String, f64)> = st
            .query_map([id], |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get(1)?)))?
            .filter_map(|r| r.ok())
            .filter(|(h, _)| !is_internal(h))
            .take(4)
            .collect();
        let active: f64 = c
            .query_row("SELECT COALESCE(SUM(seconds), 0) FROM activity WHERE session_id = ?1 AND active = 1", [id], |r| r.get(0))
            .unwrap_or(0.0);
        let seconds = (end - start) as f64;
        let by_claude = summary.is_some();
        let summary = summary.unwrap_or_else(|| {
            let mut s = format!("{} for {}", when(start, offset), duration(seconds));
            if top.is_empty() {
                s.push_str(". No browsing was tracked in this session.");
            } else {
                let parts: Vec<String> = top.iter().map(|(h, t)| format!("{h} ({})", duration(*t))).collect();
                s.push_str(&format!(": mostly {}.", parts.join(", ")));
            }
            s
        });
        out.push(SessionView { id, started_at: start, ended_at: end, seconds, active, top_hosts: top, summary, by_claude, current: is_current });
    }
    Ok(out)
}

// ---------------- memories ----------------

struct Doc {
    kind: &'static str,
    key: String,
    label: String,
    text: String,
    weight: f64,
}

/// Rebuild a person's memories from their data (facts written by Claude are kept).
pub fn rebuild_memories(db: &Db, profile: i64) -> Result<usize> {
    let offset = utc_offset(db);
    let mut docs: Vec<Doc> = vec![];

    for s in site_stats(db, profile)?.into_iter().take(80) {
        let mut text = s.host.clone();
        if let Some(t) = &s.title {
            text.push_str(&format!(". {t}"));
        }
        let mut facts = vec![];
        if s.focused > 0.0 {
            facts.push(format!("{} in front", duration(s.focused)));
        }
        if s.visits > 0 {
            facts.push(format!("{} visits", s.visits));
        }
        if let Some(h) = s.peak_hour {
            facts.push(format!("busiest around {}", hour_label(h)));
        }
        if !facts.is_empty() {
            text.push_str(&format!(". {}.", facts.join(", ")));
        }
        docs.push(Doc { kind: "site", key: s.host.clone(), label: s.host.clone(), text, weight: 1.0 + s.focused / 60.0 + s.visits as f64 });
    }

    let c = db.conn();
    let mut st = c.prepare(
        "SELECT url, host, MAX(title), COUNT(*) n FROM history WHERE profile_id = ?1 AND title <> ''
         GROUP BY url ORDER BY n DESC LIMIT 140",
    )?;
    let pages: Vec<(String, String, String, i64)> =
        st.query_map([profile], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.filter_map(|r| r.ok()).collect();
    for (url, host, title, n) in pages {
        let label: String = title.chars().take(60).collect();
        docs.push(Doc { kind: "page", key: url, label, text: format!("{title}. {host}"), weight: n as f64 });
    }

    for s in sessions(db, profile, 60, None)? {
        if s.top_hosts.is_empty() && !s.by_claude {
            continue;
        }
        docs.push(Doc {
            kind: "session",
            key: s.id.to_string(),
            label: format!("Session {}", when(s.started_at, offset)),
            text: s.summary.clone(),
            weight: 1.0 + s.active / 60.0,
        });
    }

    let h = habits(db, profile, offset)?;
    for t in top_transitions(&h, 14).into_iter().filter(|t| t.count >= 2) {
        docs.push(Doc {
            kind: "habit",
            key: format!("{}>{}", t.from, t.to),
            label: format!("{} → {}", t.from, t.to),
            text: format!("After {}, next is {} ({}% of {} times). {} {}", t.from, t.to, (t.probability * 100.0).round(), t.count, t.from, t.to),
            weight: t.count as f64,
        });
    }

    let tx = c.unchecked_transaction()?;
    tx.execute("DELETE FROM memories WHERE profile_id = ?1 AND kind <> 'fact'", [profile])?;
    let ts = now();
    for d in &docs {
        tx.execute(
            "INSERT OR REPLACE INTO memories (profile_id, kind, key, label, text, weight, vector, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![profile, d.kind, d.key, d.label, d.text, d.weight, to_blob(&embed(&d.text)), ts],
        )?;
    }
    tx.commit()?;
    Ok(docs.len())
}

/// Save what Claude learned from a session: a summary, facts (as memories) and an updated persona.
pub fn save_reflection(db: &Db, profile: i64, session: i64, summary: &str, facts: &[String], persona: Option<&str>) -> Result<()> {
    let c = db.conn();
    c.execute("UPDATE sessions SET summary = ?1, reflected_at = ?2 WHERE id = ?3 AND profile_id = ?4", params![summary, now(), session, profile])?;
    for f in facts.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let key = format!("{:016x}", fnv(f.to_lowercase().as_bytes()));
        let label: String = f.chars().take(60).collect();
        c.execute(
            "INSERT INTO memories (profile_id, kind, key, label, text, weight, vector, created_at, updated_at)
             VALUES (?1, 'fact', ?2, ?3, ?4, 2, ?5, ?6, ?6)
             ON CONFLICT(profile_id, kind, key) DO UPDATE SET weight = weight + 1, updated_at = excluded.updated_at",
            params![profile, key, label, f, to_blob(&embed(f)), now()],
        )?;
    }
    // Keep the newest 200 facts.
    c.execute(
        "DELETE FROM memories WHERE profile_id = ?1 AND kind = 'fact' AND id NOT IN
           (SELECT id FROM memories WHERE profile_id = ?1 AND kind = 'fact' ORDER BY updated_at DESC LIMIT 200)",
        [profile],
    )?;
    if let Some(p) = persona.filter(|p| !p.trim().is_empty()) {
        db.set_setting(&format!("persona:{profile}"), p.trim())?;
    }
    db.log(Some(profile), "session_reflected", serde_json::json!({ "session": session, "facts": facts.len() }))?;
    Ok(())
}

/// Remember one fact (from an agent's `remember` tool).
pub fn save_fact(db: &Db, profile: i64, fact: &str) -> Result<()> {
    let key = format!("{:016x}", fnv(fact.to_lowercase().as_bytes()));
    let label: String = fact.chars().take(60).collect();
    db.conn().execute(
        "INSERT INTO memories (profile_id, kind, key, label, text, weight, vector, created_at, updated_at)
         VALUES (?1, 'fact', ?2, ?3, ?4, 2, ?5, ?6, ?6)
         ON CONFLICT(profile_id, kind, key) DO UPDATE SET weight = weight + 1, updated_at = excluded.updated_at",
        params![profile, key, label, fact, to_blob(&embed(fact)), now()],
    )?;
    Ok(())
}

/// The newest finished session with something in it that Claude hasn't reflected on yet.
pub fn session_to_reflect(db: &Db, profile: i64, current: Option<i64>) -> Option<i64> {
    db.conn()
        .query_row(
            "SELECT s.id FROM sessions s WHERE s.profile_id = ?1 AND s.reflected_at IS NULL AND s.id <> ?2
               AND (SELECT COALESCE(SUM(seconds), 0) FROM activity a WHERE a.session_id = s.id AND a.focused = 1) >= 60
             ORDER BY s.started_at DESC LIMIT 1",
            params![profile, current.unwrap_or(-1)],
            |r| r.get(0),
        )
        .ok()
}

/// What happened in one session, as plain text for Claude to reflect on.
pub fn session_digest(db: &Db, profile: i64, session: i64) -> Result<String> {
    let c = db.conn();
    let offset = utc_offset(db);
    let name: String = c.query_row("SELECT name FROM profiles WHERE id = ?1", [profile], |r| r.get(0))?;
    let s = sessions(db, profile, 400, None)?.into_iter().find(|s| s.id == session).ok_or_else(|| anyhow::anyhow!("No such session"))?;
    let mut out = format!(
        "Person: {name}\nSession: {} to {} ({}), active {}\n",
        when(s.started_at, offset),
        clock(s.ended_at, offset),
        duration(s.seconds),
        duration(s.active)
    );
    let mut st = c.prepare(
        "SELECT ts, browser, desktop, host, title FROM activity WHERE session_id = ?1 AND focused = 1 ORDER BY ts",
    )?;
    let rows: Vec<(i64, Option<i64>, Option<i64>, Option<String>, Option<String>)> =
        st.query_map([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.filter_map(|r| r.ok()).collect();
    out.push_str("What was in front, in order (site — page title, from when, browser, desktop):\n");
    let mut last: Option<(String, String)> = None;
    let mut lines = 0;
    for (ts, b, d, host, title) in rows {
        let host = host.unwrap_or_default();
        let title = title.unwrap_or_default();
        if last.as_ref() == Some(&(host.clone(), title.clone())) {
            continue;
        }
        last = Some((host.clone(), title.clone()));
        out.push_str(&format!("- {} — {} ({}, Browser {}, Desktop {})\n", host, title, clock(ts, offset), b.unwrap_or(0), d.unwrap_or(0)));
        lines += 1;
        if lines >= 120 {
            out.push_str("- …\n");
            break;
        }
    }
    let mut st = c.prepare(
        "SELECT host, title FROM history WHERE profile_id = ?1 AND visited_at BETWEEN ?2 AND ?3 ORDER BY visited_at LIMIT 80",
    )?;
    let visits: Vec<(String, Option<String>)> =
        st.query_map(params![profile, s.started_at, s.ended_at], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|r| r.ok()).collect();
    if !visits.is_empty() {
        out.push_str("Pages visited:\n");
        for (h, t) in visits {
            out.push_str(&format!("- {} — {}\n", h, t.unwrap_or_default()));
        }
    }
    Ok(out)
}

// ---------------- the vector map ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapPoint {
    pub id: i64,
    pub kind: String,
    pub label: String,
    pub text: String,
    pub weight: f64,
    pub x: f64,
    pub y: f64,
    pub cluster: usize,
    pub neighbors: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapCluster {
    pub id: usize,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub size: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorMap {
    pub points: Vec<MapPoint>,
    pub clusters: Vec<MapCluster>,
    pub dims: usize,
    /// Share of the variation kept by the two axes.
    pub variance: [f64; 2],
    pub total: usize,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Top principal component of the rows of `x` (already centred), by power iteration.
fn principal(x: &[Vec<f64>], seed: u64) -> (Vec<f64>, f64) {
    let d = x.first().map(|r| r.len()).unwrap_or(0);
    let mut rng = Rng(seed);
    let mut v: Vec<f64> = (0..d).map(|_| rng.next() - 0.5).collect();
    let mut lambda = 0.0;
    for _ in 0..80 {
        let xv: Vec<f64> = x.iter().map(|r| r.iter().zip(&v).map(|(a, b)| a * b).sum()).collect();
        let mut w = vec![0.0; d];
        for (r, s) in x.iter().zip(&xv) {
            for (wi, ri) in w.iter_mut().zip(r) {
                *wi += ri * s;
            }
        }
        let norm = w.iter().map(|a| a * a).sum::<f64>().sqrt();
        if norm < 1e-12 {
            break;
        }
        lambda = norm;
        v = w.into_iter().map(|a| a / norm).collect();
    }
    (v, lambda)
}

fn kmeans(vs: &[Vec<f32>], k: usize) -> Vec<usize> {
    let n = vs.len();
    if k <= 1 || n <= k {
        return (0..n).map(|i| if k <= 1 { 0 } else { i % k.max(1) }).collect();
    }
    let mut rng = Rng(0x9E3779B97F4A7C15);
    // k-means++ seeding
    let mut centers: Vec<Vec<f32>> = vec![vs[(rng.next() * n as f64) as usize % n].clone()];
    while centers.len() < k {
        let d2: Vec<f64> = vs
            .iter()
            .map(|v| centers.iter().map(|c| (1.0 - dot(v, c)) as f64).fold(f64::MAX, f64::min).max(0.0))
            .collect();
        let total: f64 = d2.iter().sum();
        let mut pick = rng.next() * total;
        let mut idx = 0;
        for (i, d) in d2.iter().enumerate() {
            pick -= d;
            if pick <= 0.0 {
                idx = i;
                break;
            }
        }
        centers.push(vs[idx].clone());
    }
    let mut assign = vec![0usize; n];
    for _ in 0..25 {
        let mut changed = false;
        for (i, v) in vs.iter().enumerate() {
            let best = (0..k).max_by(|&a, &b| dot(v, &centers[a]).total_cmp(&dot(v, &centers[b]))).unwrap_or(0);
            if assign[i] != best {
                assign[i] = best;
                changed = true;
            }
        }
        for (c, center) in centers.iter_mut().enumerate() {
            let mut sum = vec![0f32; DIM];
            let mut count = 0;
            for (v, a) in vs.iter().zip(&assign) {
                if *a == c {
                    sum.iter_mut().zip(v).for_each(|(s, x)| *s += x);
                    count += 1;
                }
            }
            if count > 0 {
                let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
                *center = sum.into_iter().map(|x| x / norm).collect();
            }
        }
        if !changed {
            break;
        }
    }
    assign
}

pub fn vector_map(db: &Db, profile: i64) -> Result<VectorMap> {
    let mut st = db.conn().prepare(
        "SELECT id, kind, label, text, weight, vector FROM memories WHERE profile_id = ?1 ORDER BY weight DESC LIMIT 400",
    )?;
    let rows: Vec<(i64, String, String, String, f64, Vec<u8>)> = st
        .query_map([profile], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .filter_map(|r| r.ok())
        .collect();
    let total: usize = db.conn().query_row("SELECT COUNT(*) FROM memories WHERE profile_id = ?1", [profile], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize;
    let n = rows.len();
    let vs: Vec<Vec<f32>> = rows.iter().map(|r| from_blob(&r.5)).collect();
    if n == 0 {
        return Ok(VectorMap { points: vec![], clusters: vec![], dims: DIM, variance: [0.0, 0.0], total });
    }

    // PCA to two axes.
    let mean: Vec<f64> = (0..DIM).map(|j| vs.iter().map(|v| v[j] as f64).sum::<f64>() / n as f64).collect();
    let centred: Vec<Vec<f64>> = vs.iter().map(|v| v.iter().zip(&mean).map(|(a, m)| *a as f64 - m).collect()).collect();
    let total_var: f64 = centred.iter().map(|r| r.iter().map(|a| a * a).sum::<f64>()).sum();
    let (pc1, l1) = principal(&centred, 17);
    let proj1: Vec<f64> = centred.iter().map(|r| r.iter().zip(&pc1).map(|(a, b)| a * b).sum()).collect();
    let deflated: Vec<Vec<f64>> = centred
        .iter()
        .zip(&proj1)
        .map(|(r, p)| r.iter().zip(&pc1).map(|(a, b)| a - p * b).collect())
        .collect();
    let (pc2, l2) = principal(&deflated, 29);
    let proj2: Vec<f64> = centred.iter().map(|r| r.iter().zip(&pc2).map(|(a, b)| a * b).sum()).collect();
    let scale = |v: &[f64]| {
        let m = v.iter().fold(0.0f64, |a, b| a.max(b.abs()));
        if m < 1e-9 { 1.0 } else { m }
    };
    let (s1, s2) = (scale(&proj1), scale(&proj2));
    let variance = if total_var > 1e-12 { [(l1 / total_var).min(1.0), (l2 / total_var).min(1.0)] } else { [0.0, 0.0] };

    // Groups.
    let k = if n < 8 { 1 } else { ((n as f64 / 5.0).sqrt().round() as usize).clamp(2, 6) };
    let assign = kmeans(&vs, k);

    // Name each group by its most common words.
    let mut clusters = vec![];
    for c in 0..k {
        let members: Vec<usize> = (0..n).filter(|i| assign[*i] == c).collect();
        if members.is_empty() {
            continue;
        }
        let mut freq: HashMap<String, usize> = HashMap::new();
        for &i in &members {
            for t in tokens(&rows[i].3).into_iter().collect::<HashSet<_>>() {
                *freq.entry(t).or_default() += 1;
            }
        }
        let mut words: Vec<(String, usize)> = freq.into_iter().collect();
        words.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let label = words.iter().take(2).map(|(w, _)| w.clone()).collect::<Vec<_>>().join(" · ");
        let x = members.iter().map(|&i| proj1[i] / s1).sum::<f64>() / members.len() as f64;
        let y = members.iter().map(|&i| proj2[i] / s2).sum::<f64>() / members.len() as f64;
        clusters.push(MapCluster { id: c, label: if label.is_empty() { format!("Group {}", c + 1) } else { label }, x, y, size: members.len() });
    }

    let points = (0..n)
        .map(|i| {
            let mut near: Vec<(i64, f64)> =
                (0..n).filter(|&j| j != i).map(|j| (rows[j].0, dot(&vs[i], &vs[j]) as f64)).collect();
            near.sort_by(|a, b| b.1.total_cmp(&a.1));
            near.truncate(4);
            MapPoint {
                id: rows[i].0,
                kind: rows[i].1.clone(),
                label: rows[i].2.clone(),
                text: rows[i].3.clone(),
                weight: rows[i].4,
                x: proj1[i] / s1,
                y: proj2[i] / s2,
                cluster: assign[i],
                neighbors: near,
            }
        })
        .collect();
    Ok(VectorMap { points, clusters, dims: DIM, variance, total })
}

/// The memories closest in meaning to a question (cosine similarity on the vectors).
pub fn search(db: &Db, profiles: &[i64], query: &str, k: usize) -> Result<Vec<(i64, String, String, f64)>> {
    let q = embed(query);
    let mut out = vec![];
    for &p in profiles {
        let mut st = db.conn().prepare("SELECT kind, text, vector FROM memories WHERE profile_id = ?1")?;
        for r in st.query_map([p], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?)))? {
            let (kind, text, blob) = r?;
            let score = dot(&q, &from_blob(&blob)) as f64;
            if score > 0.05 {
                out.push((p, kind, text, score));
            }
        }
    }
    out.sort_by(|a, b| b.3.total_cmp(&a.3));
    out.truncate(k);
    Ok(out)
}

// ---------------- insights for the Learning screen ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub security_level: i64,
    pub security_label: String,
    pub app_seconds: f64,
    pub open_seconds: f64,
    pub focused_seconds: f64,
    pub active_seconds: f64,
    pub sessions: i64,
    pub last_active: Option<i64>,
    pub top_site: Option<String>,
    pub memories: i64,
    pub samples: i64,
    pub visits: i64,
    pub readiness: f64,
}

pub fn security_label(level: i64) -> String {
    match level {
        3 => "Level 3 · Admin".into(),
        1 => "Level 1 · Restricted".into(),
        _ => "Level 2 · Standard".into(),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessPart {
    pub label: String,
    pub value: f64,
    pub detail: String,
}

fn readiness(active: f64, sessions: i64, transitions: usize, pred: &Prediction, facts: i64) -> (f64, Vec<ReadinessPart>) {
    let parts = vec![
        ReadinessPart {
            label: "Time observed".into(),
            value: (active / 36000.0).min(1.0),
            detail: format!("{} of active use (goal: 10 h)", duration(active)),
        },
        ReadinessPart {
            label: "Sessions".into(),
            value: (sessions as f64 / 15.0).min(1.0),
            detail: format!("{sessions} sessions (goal: 15)"),
        },
        ReadinessPart {
            label: "Habits".into(),
            value: (transitions as f64 / 150.0).min(1.0),
            detail: format!("{transitions} site-to-site steps seen (goal: 150)"),
        },
        ReadinessPart {
            label: "Prediction".into(),
            value: pred.hit3.unwrap_or(0.0),
            detail: match pred.hit3 {
                Some(h) => format!("next site guessed right {}% of the time (top 3, {} guesses)", (h * 100.0).round(), pred.evaluated),
                None => format!("needs at least 5 guesses to score ({} so far)", pred.evaluated),
            },
        },
        ReadinessPart {
            label: "Reflections".into(),
            value: (facts as f64 / 20.0).min(1.0),
            detail: format!("{facts} facts written by Claude (goal: 20)"),
        },
    ];
    let weights = [0.25, 0.15, 0.2, 0.25, 0.15];
    let score = parts.iter().zip(weights).map(|(p, w)| p.value * w).sum();
    (score, parts)
}

struct Totals {
    open: f64,
    focused: f64,
    active: f64,
    samples: i64,
    last_ts: Option<i64>,
}

fn totals(db: &Db, profile: i64) -> Totals {
    db.conn()
        .query_row(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(CASE WHEN focused = 1 THEN seconds END), 0),
                    COALESCE(SUM(CASE WHEN active = 1 THEN seconds END), 0), COUNT(*), MAX(ts)
             FROM activity WHERE profile_id = ?1",
            [profile],
            |r| Ok(Totals { open: r.get(0)?, focused: r.get(1)?, active: r.get(2)?, samples: r.get(3)?, last_ts: r.get(4)? }),
        )
        .unwrap_or(Totals { open: 0.0, focused: 0.0, active: 0.0, samples: 0, last_ts: None })
}

fn count(db: &Db, sql: &str, profile: i64) -> i64 {
    db.conn().query_row(sql, [profile], |r| r.get(0)).unwrap_or(0)
}

pub fn card(db: &Db, profile: i64, current: Option<i64>) -> Result<Card> {
    let p = db.profile(profile)?;
    let t = totals(db, profile);
    let ss = sessions(db, profile, 1000, current)?;
    let app_seconds: f64 = ss.iter().map(|s| s.seconds).sum();
    let h = habits(db, profile, utc_offset(db))?;
    let facts = count(db, "SELECT COUNT(*) FROM memories WHERE profile_id = ?1 AND kind = 'fact'", profile);
    let (score, _) = readiness(t.active, ss.len() as i64, h.transitions, &h.prediction, facts);
    let level = db.security_level(profile);
    let last_history: Option<i64> =
        db.conn().query_row("SELECT MAX(visited_at) FROM history WHERE profile_id = ?1", [profile], |r| r.get(0)).ok().flatten();
    Ok(Card {
        id: p.id,
        name: p.name,
        role: p.role,
        security_level: level,
        security_label: security_label(level),
        app_seconds,
        open_seconds: t.open,
        focused_seconds: t.focused,
        active_seconds: t.active,
        sessions: ss.len() as i64,
        last_active: [t.last_ts, last_history, p.last_used_at].into_iter().flatten().max(),
        top_site: site_stats(db, profile)?.into_iter().next().map(|s| s.host),
        memories: count(db, "SELECT COUNT(*) FROM memories WHERE profile_id = ?1", profile),
        samples: t.samples,
        visits: count(db, "SELECT COUNT(*) FROM history WHERE profile_id = ?1", profile),
        readiness: score,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayStat {
    pub day: String,
    pub label: String,
    pub active: f64,
    pub focused: f64,
    pub visits: i64,
    pub guesses: u32,
    pub accuracy: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Insights {
    pub card: Card,
    pub first_seen: Option<i64>,
    pub sites: Vec<SiteStat>,
    /// 7 rows (Sunday first) × 24 hours: active seconds.
    pub heat_active: Vec<Vec<f64>>,
    /// 7 × 24: page visits from Chrome history.
    pub heat_visits: Vec<Vec<f64>>,
    pub days: Vec<DayStat>,
    pub desktops: Vec<(i64, f64)>,
    pub browsers: Vec<(i64, f64)>,
    pub sessions: Vec<SessionView>,
    pub transitions: Vec<Transition>,
    pub prediction: Prediction,
    pub readiness: Vec<ReadinessPart>,
    pub memory_kinds: Vec<(String, i64)>,
    pub facts: Vec<String>,
    pub persona: Option<String>,
    pub transitions_seen: usize,
}

pub fn insights(db: &Db, profile: i64, current: Option<i64>) -> Result<Insights> {
    let offset = utc_offset(db);
    let card = card(db, profile, current)?;
    let c = db.conn();
    let heat = |sql: &str| -> Result<Vec<Vec<f64>>> {
        let mut grid = vec![vec![0.0; 24]; 7];
        let mut st = c.prepare(sql)?;
        for r in st.query_map([profile], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, f64>(2)?)))? {
            let (d, h, v) = r?;
            if (0..7).contains(&d) && (0..24).contains(&h) {
                grid[d as usize][h as usize] += v;
            }
        }
        Ok(grid)
    };
    let heat_active = heat(
        "SELECT CAST(strftime('%w', ts, 'unixepoch', 'localtime') AS INTEGER), CAST(strftime('%H', ts, 'unixepoch', 'localtime') AS INTEGER), SUM(seconds)
         FROM activity WHERE profile_id = ?1 AND active = 1 GROUP BY 1, 2",
    )?;
    let heat_visits = heat(
        "SELECT CAST(strftime('%w', visited_at, 'unixepoch', 'localtime') AS INTEGER), CAST(strftime('%H', visited_at, 'unixepoch', 'localtime') AS INTEGER), COUNT(*) * 1.0
         FROM history WHERE profile_id = ?1 GROUP BY 1, 2",
    )?;

    let h = habits(db, profile, offset)?;
    // The last 14 days.
    let today = (now() + offset).div_euclid(86400);
    let mut days = vec![];
    for back in (0..14).rev() {
        let day = today - back;
        let start = day * 86400 - offset;
        let end = start + 86400;
        let (active, focused): (f64, f64) = c
            .query_row(
                "SELECT COALESCE(SUM(CASE WHEN active = 1 THEN seconds END), 0), COALESCE(SUM(CASE WHEN focused = 1 THEN seconds END), 0)
                 FROM activity WHERE profile_id = ?1 AND ts >= ?2 AND ts < ?3",
                params![profile, start, end],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0.0, 0.0));
        let visits: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM history WHERE profile_id = ?1 AND visited_at >= ?2 AND visited_at < ?3",
                params![profile, start, end],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let key = day_key(start, offset);
        let (guesses, hits) = h.daily.get(&key).copied().unwrap_or((0, 0));
        let (_, m, d) = civil(day);
        days.push(DayStat {
            label: format!("{m}/{d}"),
            day: key,
            active,
            focused,
            visits,
            guesses,
            accuracy: (guesses > 0).then(|| hits as f64 / guesses as f64),
        });
    }

    let pairs = |sql: &str| -> Result<Vec<(i64, f64)>> {
        let mut st = c.prepare(sql)?;
        let v = st.query_map([profile], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))?.filter_map(|r| r.ok()).collect();
        Ok(v)
    };
    let desktops = pairs("SELECT desktop, SUM(seconds) FROM activity WHERE profile_id = ?1 AND focused = 1 AND desktop IS NOT NULL GROUP BY desktop ORDER BY desktop")?;
    let browsers = pairs("SELECT browser, SUM(seconds) FROM activity WHERE profile_id = ?1 AND focused = 1 AND browser IS NOT NULL GROUP BY browser ORDER BY browser")?;

    let mut st = c.prepare("SELECT kind, COUNT(*) FROM memories WHERE profile_id = ?1 GROUP BY kind ORDER BY 2 DESC")?;
    let memory_kinds = st.query_map([profile], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|r| r.ok()).collect();
    let mut st = c.prepare("SELECT text FROM memories WHERE profile_id = ?1 AND kind = 'fact' ORDER BY weight DESC, updated_at DESC LIMIT 12")?;
    let facts = st.query_map([profile], |r| r.get(0))?.filter_map(|r| r.ok()).collect();
    let facts_n = count(db, "SELECT COUNT(*) FROM memories WHERE profile_id = ?1 AND kind = 'fact'", profile);
    let (_, readiness_parts) = readiness(card.active_seconds, card.sessions, h.transitions, &h.prediction, facts_n);
    let first_seen: Option<i64> = c
        .query_row(
            "SELECT MIN(t) FROM (SELECT MIN(ts) t FROM activity WHERE profile_id = ?1 UNION ALL SELECT MIN(visited_at) FROM history WHERE profile_id = ?1 UNION ALL SELECT MIN(started_at) FROM sessions WHERE profile_id = ?1)",
            [profile],
            |r| r.get(0),
        )
        .ok()
        .flatten();

    Ok(Insights {
        first_seen,
        sites: site_stats(db, profile)?.into_iter().take(12).collect(),
        heat_active,
        heat_visits,
        days,
        desktops,
        browsers,
        sessions: sessions(db, profile, 20, current)?,
        transitions: top_transitions(&h, 10),
        transitions_seen: h.transitions,
        prediction: h.prediction,
        readiness: readiness_parts,
        memory_kinds,
        facts,
        persona: db.setting(&format!("persona:{profile}")),
        card,
    })
}

// ---------------- welcome back ----------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recap {
    pub session_id: i64,
    pub text: String,
    pub when: String,
    pub seconds: f64,
    pub top_hosts: Vec<(String, f64)>,
    pub last_title: Option<String>,
    pub last_host: Option<String>,
    pub last_browser: Option<i64>,
    pub last_desktop: Option<i64>,
}

/// A short "here's where you left off" from the last session before `current`.
pub fn recap(db: &Db, profile: i64, current: Option<i64>) -> Result<Option<Recap>> {
    let offset = utc_offset(db);
    // The most recent earlier session where something actually happened (tracked sites or
    // pages in Chrome history); if none did, the most recent one.
    let earlier: Vec<SessionView> = sessions(db, profile, 12, None)?.into_iter().filter(|s| Some(s.id) != current).collect();
    let had_pages = |s: &SessionView| -> bool {
        db.conn()
            .query_row(
                "SELECT COUNT(*) FROM history WHERE profile_id = ?1 AND visited_at BETWEEN ?2 AND ?3",
                params![profile, s.started_at, s.ended_at.max(s.started_at + 60)],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            > 0
    };
    let pick = earlier.iter().position(|s| !s.top_hosts.is_empty() || had_pages(s)).unwrap_or(0);
    let Some(s) = earlier.into_iter().nth(pick) else { return Ok(None) };
    let last: Option<(Option<String>, Option<String>, Option<i64>, Option<i64>)> = db
        .conn()
        .query_row(
            "SELECT title, host, browser, desktop FROM activity WHERE session_id = ?1 AND focused = 1
               AND host NOT IN ('Image', 'Start page', 'New tab') ORDER BY ts DESC LIMIT 1",
            [s.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let images: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM events WHERE profile_id = ?1 AND kind = 'image_applied' AND ts BETWEEN ?2 AND ?3",
            params![profile, s.started_at, s.ended_at],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let when_text = when(s.started_at, offset);
    // Sites from tracking; for sessions before tracking (or with GENIQ in the background),
    // the pages from Chrome history in the same window of time.
    let mut top_hosts = s.top_hosts.clone();
    let mut from_history = false;
    if top_hosts.is_empty() {
        let mut st = db.conn().prepare(
            "SELECT host, COUNT(*) n FROM history WHERE profile_id = ?1 AND visited_at BETWEEN ?2 AND ?3 GROUP BY host ORDER BY n DESC LIMIT 4",
        )?;
        top_hosts = st
            .query_map(params![profile, s.started_at, s.ended_at.max(s.started_at + 60)], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        from_history = !top_hosts.is_empty();
    }
    let mut text = if s.seconds >= 60.0 { format!("Last time ({when_text}, {}) ", duration(s.seconds)) } else { format!("Last time ({when_text}) ") };
    match (top_hosts.len(), from_history) {
        (0, _) => text.push_str("you opened your browsers but didn't browse long enough for GENIQ to see a site."),
        (1, true) => text.push_str(&format!("you were looking things up on {}.", top_hosts[0].0)),
        (_, true) => text.push_str(&format!("you visited {} and {}.", top_hosts[0].0, top_hosts[1].0)),
        (1, false) => text.push_str(&format!("you spent your time on {}.", top_hosts[0].0)),
        (_, false) => text.push_str(&format!("you were mostly on {} and {}.", top_hosts[0].0, top_hosts[1].0)),
    }
    if from_history {
        let last_page: Option<String> = db
            .conn()
            .query_row(
                "SELECT title FROM history WHERE profile_id = ?1 AND visited_at BETWEEN ?2 AND ?3 AND title <> '' ORDER BY visited_at DESC LIMIT 1",
                params![profile, s.started_at, s.ended_at.max(s.started_at + 60)],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(t) = last_page {
            text.push_str(&format!(" The last page was “{t}”."));
        }
    }
    let (mut last_title, mut last_host, mut last_browser, mut last_desktop) = (None, None, None, None);
    if let Some((title, host, b, d)) = last {
        if let Some(t) = title.as_ref().filter(|t| !t.is_empty()) {
            text.push_str(&format!(" You left off on “{t}”"));
            if let Some(b) = b {
                text.push_str(&format!(" in Browser {b}"));
            }
            if let Some(d) = d {
                text.push_str(&format!(" on Desktop {d}"));
            }
            text.push('.');
        }
        (last_title, last_host, last_browser, last_desktop) = (title, host, b, d);
    }
    if images > 0 {
        text.push_str(&format!(" You put {} image{} on your browsers.", images, if images == 1 { "" } else { "s" }));
    }
    Ok(Some(Recap {
        session_id: s.id,
        text,
        when: when_text,
        seconds: s.seconds,
        top_hosts,
        last_title,
        last_host,
        last_browser,
        last_desktop,
    }))
}

// ---------------- context for Claude ----------------

/// Everything Claude needs to answer questions about one person, kept short.
pub fn profile_digest(db: &Db, profile: i64, current: Option<i64>) -> Result<String> {
    let i = insights(db, profile, current)?;
    let c = &i.card;
    let mut out = format!(
        "## {} ({}, {})\nTime in GENIQ: {} over {} sessions. Browsing: {} open, {} in front, {} active. Pages in Chrome history: {}. Last active: {}.\n",
        c.name,
        c.role,
        c.security_label,
        duration(c.app_seconds),
        c.sessions,
        duration(c.open_seconds),
        duration(c.focused_seconds),
        duration(c.active_seconds),
        c.visits,
        c.last_active.map(|t| when(t, utc_offset(db))).unwrap_or_else(|| "never".into()),
    );
    if !i.sites.is_empty() {
        out.push_str("Top sites (time in front, visits, busiest hour):\n");
        for s in i.sites.iter().take(8) {
            out.push_str(&format!(
                "- {}{}: {}, {} visits{}\n",
                s.host,
                s.title.as_ref().map(|t| format!(" (\"{t}\")")).unwrap_or_default(),
                duration(s.focused),
                s.visits,
                s.peak_hour.map(|h| format!(", around {}", hour_label(h))).unwrap_or_default()
            ));
        }
    }
    if !i.transitions.is_empty() {
        out.push_str("Habits (after → next, share):\n");
        for t in i.transitions.iter().take(6) {
            out.push_str(&format!("- {} → {} ({}%, {} times)\n", t.from, t.to, (t.probability * 100.0).round(), t.count));
        }
    }
    if let Some(h) = i.prediction.hit3 {
        out.push_str(&format!("Next-site prediction accuracy (top 3): {}% over {} guesses.\n", (h * 100.0).round(), i.prediction.evaluated));
    }
    let busiest: Vec<(usize, f64)> = (0..24).map(|h| (h, i.heat_active.iter().map(|d| d[h]).sum())).filter(|(_, v)| *v > 0.0).collect();
    if let Some((h, _)) = busiest.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
        out.push_str(&format!("Most active hour: around {}.\n", hour_label(*h as i64)));
    }
    if !i.sessions.is_empty() {
        out.push_str("Recent sessions:\n");
        for s in i.sessions.iter().take(5) {
            out.push_str(&format!("- {}{}\n", s.summary, if s.current { " (now)" } else { "" }));
        }
    }
    if !i.facts.is_empty() {
        out.push_str("Facts learned:\n");
        for f in i.facts.iter().take(10) {
            out.push_str(&format!("- {f}\n"));
        }
    }
    if let Some(p) = &i.persona {
        out.push_str(&format!("Persona: {p}\n"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_texts_have_similar_vectors() {
        let a = embed("github.com pull requests deskmind review");
        let b = embed("github.com issues deskmind");
        let c = embed("recipes chicken dinner cooking");
        assert!(dot(&a, &b) > dot(&a, &c));
        assert!((dot(&a, &a) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn dates_and_durations_read_well() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20425), (2025, 12, 3));
        assert_eq!(duration(42.0), "42 sec");
        assert_eq!(duration(3900.0), "1 h 5 min");
        assert_eq!(clock(0, 0), "12:00 AM");
        assert_eq!(clock(13 * 3600 + 5 * 60, 0), "1:05 PM");
    }

    #[test]
    fn habits_are_counted_from_real_order() {
        let seq: Vec<(i64, String)> = ["a", "b", "a", "b", "a", "c"].iter().enumerate().map(|(i, h)| (i as i64 * 60, h.to_string())).collect();
        let t = transitions_of(&seq);
        assert_eq!(t.len(), 5);
        assert_eq!(t[0].1, "a");
        assert_eq!(t[0].2, "b");
    }
}
