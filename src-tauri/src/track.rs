//! Time tracking. Every few seconds, while a profile is open, each of its browser windows gets a
//! row: what it was showing, whether it was the window in front ("focused"), and whether the
//! person was actually using the computer ("active" = focused and input in the last minute).
//! Summing `seconds` gives open time, focused time and active time per site, browser and desktop.

use crate::chrome::{Chrome, ChromeWindow};
use crate::db::{Db, now};
use crate::layout::LiveBrowser;
use crate::pages;
use anyhow::Result;
use deskmind_platform::Focus;
use rusqlite::params;

/// How often the watcher samples.
pub const TICK_SECONDS: u64 = 5;
/// No keyboard or mouse for this long and the person counts as away.
pub const IDLE_AFTER: f64 = 60.0;

pub struct Sample {
    pub browser: i64,
    pub desktop: Option<i64>,
    pub host: String,
    pub url: String,
    pub title: String,
    pub focused: bool,
    pub active: bool,
}

/// A readable "site" for a URL. GENIQ's own pages get plain names.
pub fn host_of(url: &str) -> String {
    if pages::image_sha_from_url(url).is_some() {
        return "Image".into();
    }
    if pages::is_slot_page(url) {
        return "Start page".into();
    }
    if url.starts_with("chrome://newtab") || url.is_empty() || url == "about:blank" {
        return "New tab".into();
    }
    match url::Url::parse(url) {
        Ok(u) => match u.host_str() {
            Some(h) => h.trim_start_matches("www.").to_string(),
            None => u.scheme().to_string(),
        },
        Err(_) => "Other".into(),
    }
}

/// True for sites that are GENIQ's own pages or empty tabs (kept out of habits and predictions).
pub fn is_internal(host: &str) -> bool {
    matches!(host, "Image" | "Start page" | "New tab" | "file" | "chrome" | "about" | "Other")
}

pub async fn sample(chrome: &Chrome, live: &[(LiveBrowser, ChromeWindow)], focus: &Focus) -> Vec<Sample> {
    let chrome_in_front = focus.front_pid == Some(chrome.pid);
    let active_now = focus.idle_seconds < IDLE_AFTER;
    let mut out = Vec::with_capacity(live.len());
    for (b, w) in live {
        let Some(tab) = chrome.visible_tab(w).await else { continue };
        let focused = chrome_in_front && b.native_id.is_some() && b.native_id == focus.front_window && !b.minimized;
        out.push(Sample {
            browser: b.number as i64,
            desktop: b.desktop.map(|d| d as i64),
            host: host_of(&tab.url),
            url: tab.url.clone(),
            title: tab.title.clone(),
            focused,
            active: focused && active_now,
        });
    }
    out
}

pub fn record(db: &Db, profile: i64, session: Option<i64>, seconds: f64, samples: &[Sample]) -> Result<()> {
    let tx = db.conn().unchecked_transaction()?;
    let ts = now();
    for s in samples {
        tx.execute(
            "INSERT INTO activity (profile_id, session_id, ts, seconds, browser, desktop, host, url, title, focused, active)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![profile, session, ts, seconds, s.browser, s.desktop, s.host, s.url, s.title, s.focused, s.active],
        )?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_readable() {
        assert_eq!(host_of("https://www.github.com/a/b"), "github.com");
        assert_eq!(host_of("chrome://newtab/"), "New tab");
        assert_eq!(host_of("file:///x/pages/slot.html?n=1"), "Start page");
        assert!(is_internal("Image"));
        assert!(!is_internal("github.com"));
    }
}
