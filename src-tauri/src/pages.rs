//! Small local pages the browsers show: the numbered start page for an empty slot, and one
//! full-window page per uploaded image ("the image takes the whole browser").

use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};
use url::Url;

const SLOT_PAGE: &str = r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>GENIQ</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>
  html, body { margin: 0; height: 100%; background: #000; color: #f5f5f5;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; }
  body { display: grid; place-items: center; text-align: center; }
  .n { font-size: min(38vw, 46vh); font-weight: 800; line-height: .9; letter-spacing: -.04em; }
  .sub { font-size: 18px; color: #a3a3a3; margin-top: 18px; }
  .hint { font-size: 14px; color: #6b6b6b; margin-top: 28px; max-width: 34ch; margin-inline: auto; line-height: 1.5; }
  svg { width: 44px; height: 44px; margin-bottom: 26px; }
</style></head>
<body><main>
  <svg viewBox="0 0 64 64" aria-hidden="true">
    <rect x="6" y="6" width="23" height="23" rx="5" fill="none" stroke="#fff" stroke-width="3.5"/>
    <rect x="35" y="6" width="23" height="23" rx="5" fill="#5b8cff"/>
    <rect x="6" y="35" width="23" height="23" rx="5" fill="none" stroke="#fff" stroke-width="3.5"/>
    <rect x="35" y="35" width="23" height="23" rx="5" fill="none" stroke="#fff" stroke-width="3.5"/>
  </svg>
  <div class="n" id="n">1</div>
  <div class="sub" id="sub">Browser 1 · Desktop 1</div>
  <div class="hint">Type a web address here, or upload an image to this browser from GENIQ.</div>
</main>
<script>
  const q = new URLSearchParams(location.search);
  const n = q.get('n') || '1', d = q.get('d') || '1', p = q.get('p') || '';
  document.getElementById('n').textContent = n;
  document.getElementById('sub').textContent = 'Browser ' + n + ' · Desktop ' + d + (p ? ' · ' + p : '');
  document.title = 'Browser ' + n + ' · GENIQ';
</script>
</body></html>
"##;

/// Writes the shared pages (safe to call every launch).
pub fn ensure_static(data_dir: &Path) -> Result<()> {
    let dir = data_dir.join("pages");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("slot.html"), SLOT_PAGE)?;
    Ok(())
}

pub fn file_url(path: &Path) -> Result<Url> {
    Url::from_file_path(path).map_err(|_| anyhow!("Bad file path: {}", path.display()))
}

pub fn slot_page_url(data_dir: &Path, number: i64, desktop: i64, profile: &str) -> Result<String> {
    let mut url = file_url(&data_dir.join("pages").join("slot.html"))?;
    url.query_pairs_mut()
        .append_pair("n", &number.to_string())
        .append_pair("d", &desktop.to_string())
        .append_pair("p", profile);
    Ok(url.to_string())
}

pub fn is_slot_page(url: &str) -> bool {
    url.starts_with("file://") && url.contains("/pages/slot.html")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Writes `view/<sha>.html`, a page that fills the whole window with the image.
pub fn image_page(profile_dir: &Path, sha: &str, ext: &str, title: &str) -> Result<PathBuf> {
    let dir = profile_dir.join("view");
    std::fs::create_dir_all(&dir)?;
    let page = dir.join(format!("{sha}.html"));
    let html = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>{title}</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>html,body{{margin:0;height:100%;background:#000}}
body{{background:#000 url("../images/{sha}.{ext}") center / cover no-repeat}}</style>
</head><body></body></html>
"#,
        title = escape(title),
    );
    std::fs::write(&page, html)?;
    Ok(page)
}

/// If `url` is one of GENIQ's image pages, the image's id (its SHA-256).
pub fn image_sha_from_url(url: &str) -> Option<String> {
    if !url.starts_with("file://") {
        return None;
    }
    let path = url.split(['?', '#']).next()?;
    let (dir, file) = path.rsplit_once('/')?;
    if !dir.ends_with("/view") {
        return None;
    }
    let sha = file.strip_suffix(".html")?;
    (sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit())).then(|| sha.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_image_sha() {
        let sha = "a".repeat(64);
        let url = format!("file:///Users/x/Library/Application%20Support/d/profiles/1/view/{sha}.html");
        assert_eq!(image_sha_from_url(&url), Some(sha));
        assert_eq!(image_sha_from_url("https://example.com/view/abc.html"), None);
        assert_eq!(image_sha_from_url("file:///tmp/view/short.html"), None);
    }
}
