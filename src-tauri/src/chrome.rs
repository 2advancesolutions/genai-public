//! Google Chrome, one instance per profile, driven over the Chrome DevTools Protocol (CDP).
//!
//! Each profile gets its own Chrome data folder, so logins and history stay separate.
//! Chrome is started with `--remote-debugging-port=0` (a random local port) and writes the
//! port to `DevToolsActivePort` in that folder; GENIQ reads it and connects. Chrome only
//! allows this for a non-default data folder, which is exactly what each profile uses.

use anyhow::{Context, Result, anyhow, bail};
use deskmind_platform::Rect;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{connect_async, tungstenite::Message};

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, String>>>>>;

pub struct Cdp {
    out: mpsc::UnboundedSender<String>,
    pending: Pending,
    next: AtomicU64,
    closed: Arc<AtomicBool>,
}

impl Cdp {
    async fn connect(ws_url: &str) -> Result<Cdp> {
        let (ws, _) = timeout(Duration::from_secs(3), connect_async(ws_url))
            .await
            .context("Chrome didn't answer")??;
        let (mut sink, mut stream) = ws.split();
        let (out, mut rx) = mpsc::unbounded_channel::<String>();
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let closed = Arc::new(AtomicBool::new(false));

        tokio::spawn(async move {
            while let Some(text) = rx.recv().await {
                if sink.send(Message::text(text)).await.is_err() {
                    break;
                }
            }
        });

        let (pending2, closed2) = (pending.clone(), closed.clone());
        tokio::spawn(async move {
            while let Some(Ok(msg)) = stream.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                let Some(id) = v.get("id").and_then(|i| i.as_u64()) else { continue }; // events are ignored for now
                let waiter = pending2.lock().ok().and_then(|mut p| p.remove(&id));
                if let Some(tx) = waiter {
                    let result = match v.get("error") {
                        Some(e) => Err(e.get("message").and_then(|m| m.as_str()).unwrap_or("Chrome error").to_string()),
                        None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    let _ = tx.send(result);
                }
            }
            closed2.store(true, Ordering::SeqCst);
            if let Ok(mut p) = pending2.lock() {
                for (_, tx) in p.drain() {
                    let _ = tx.send(Err("Chrome closed".into()));
                }
            }
        });

        Ok(Cdp { out, pending, next: AtomicU64::new(1), closed })
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub async fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        if self.is_closed() {
            bail!("Chrome is closed");
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let (tx, rx) = oneshot::channel();
        self.pending.lock().map_err(|_| anyhow!("lock"))?.insert(id, tx);
        self.out.send(msg.to_string()).map_err(|_| anyhow!("Chrome is closed"))?;
        match timeout(Duration::from_secs(15), rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(anyhow!("{method}: {e}")),
            Ok(Err(_)) => Err(anyhow!("Chrome closed")),
            Err(_) => {
                if let Ok(mut p) = self.pending.lock() {
                    p.remove(&id);
                }
                Err(anyhow!("{method}: Chrome took too long"))
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub target_id: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeWindow {
    pub window_id: i64,
    pub bounds: Rect,
    pub state: String,
    pub tabs: Vec<Tab>,
}

pub struct Chrome {
    pub cdp: Cdp,
    pub pid: u32,
}

fn active_port_file(dir: &Path) -> PathBuf {
    dir.join("DevToolsActivePort")
}

async fn connect_existing(dir: &Path) -> Option<Chrome> {
    let text = tokio::fs::read_to_string(active_port_file(dir)).await.ok()?;
    let mut lines = text.lines();
    let port: u16 = lines.next()?.trim().parse().ok()?;
    let path = lines.next()?.trim().to_string();
    let cdp = Cdp::connect(&format!("ws://127.0.0.1:{port}{path}")).await.ok()?;
    let info = cdp.call("SystemInfo.getProcessInfo", json!({}), None).await.ok()?;
    let pid = info["processInfo"]
        .as_array()?
        .iter()
        .find(|p| p["type"] == "browser")
        .and_then(|p| p["id"].as_u64())? as u32;
    Some(Chrome { cdp, pid })
}

/// Connect to this profile's Chrome; start it first when `launch` is true and it isn't running.
pub async fn connect(dir: &Path, launch: bool) -> Result<Option<Chrome>> {
    if let Some(c) = connect_existing(dir).await {
        return Ok(Some(c));
    }
    if !launch {
        return Ok(None);
    }
    std::fs::create_dir_all(dir)?;
    let _ = std::fs::remove_file(active_port_file(dir));
    let args = vec![
        format!("--user-data-dir={}", dir.display()),
        "--remote-debugging-port=0".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--no-startup-window".into(),
        "--hide-crash-restore-bubble".into(),
    ];
    deskmind_platform::launch_chrome(&args)?;
    for _ in 0..100 {
        sleep(Duration::from_millis(200)).await;
        if let Some(c) = connect_existing(dir).await {
            return Ok(Some(c));
        }
    }
    bail!("Chrome started but GENIQ couldn't connect to it.")
}

impl Chrome {
    /// Every browser window with its tabs, in Chrome's order.
    pub async fn windows(&self) -> Result<Vec<ChromeWindow>> {
        let targets = self.cdp.call("Target.getTargets", json!({}), None).await?;
        let mut order: Vec<i64> = vec![];
        let mut by_id: HashMap<i64, ChromeWindow> = HashMap::new();
        for t in targets["targetInfos"].as_array().cloned().unwrap_or_default() {
            let url = t["url"].as_str().unwrap_or("").to_string();
            if t["type"] != "page" || url.starts_with("devtools://") {
                continue;
            }
            let target_id = t["targetId"].as_str().unwrap_or("").to_string();
            let Ok(w) = self.cdp.call("Browser.getWindowForTarget", json!({ "targetId": target_id }), None).await else {
                continue;
            };
            let Some(window_id) = w["windowId"].as_i64() else { continue };
            let b = &w["bounds"];
            let entry = by_id.entry(window_id).or_insert_with(|| {
                order.push(window_id);
                ChromeWindow {
                    window_id,
                    bounds: Rect {
                        x: b["left"].as_f64().unwrap_or(0.0),
                        y: b["top"].as_f64().unwrap_or(0.0),
                        width: b["width"].as_f64().unwrap_or(0.0),
                        height: b["height"].as_f64().unwrap_or(0.0),
                    },
                    state: b["windowState"].as_str().unwrap_or("normal").to_string(),
                    tabs: vec![],
                }
            });
            entry.tabs.push(Tab { target_id, url, title: t["title"].as_str().unwrap_or("").to_string() });
        }
        Ok(order.into_iter().filter_map(|id| by_id.remove(&id)).collect())
    }

    /// Open a new window with these tabs. Returns Chrome's window id.
    pub async fn open_window(&self, urls: &[String]) -> Result<i64> {
        let first_url = urls.first().ok_or_else(|| anyhow!("No address to open"))?;
        let first = self.cdp.call("Target.createTarget", json!({ "url": first_url, "newWindow": true }), None).await?;
        let first_id = first["targetId"].as_str().unwrap_or("").to_string();
        for url in &urls[1..] {
            // goes into the window that was just created, which is now the active one
            self.cdp.call("Target.createTarget", json!({ "url": url }), None).await?;
        }
        if urls.len() > 1 {
            let _ = self.cdp.call("Target.activateTarget", json!({ "targetId": first_id }), None).await;
        }
        let w = self.cdp.call("Browser.getWindowForTarget", json!({ "targetId": first_id }), None).await?;
        w["windowId"].as_i64().ok_or_else(|| anyhow!("Chrome didn't say which window it opened"))
    }

    pub async fn set_bounds(&self, window_id: i64, r: Rect) -> Result<()> {
        let _ = self
            .cdp
            .call("Browser.setWindowBounds", json!({ "windowId": window_id, "bounds": { "windowState": "normal" } }), None)
            .await;
        self.cdp
            .call(
                "Browser.setWindowBounds",
                json!({ "windowId": window_id, "bounds": {
                    "left": r.x.round() as i64, "top": r.y.round() as i64,
                    "width": r.width.round() as i64, "height": r.height.round() as i64 } }),
                None,
            )
            .await?;
        Ok(())
    }

    async fn with_session<F, Fut, T>(&self, target_id: &str, f: F) -> Result<T>
    where
        F: FnOnce(String) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let s = self.cdp.call("Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }), None).await?;
        let session = s["sessionId"].as_str().ok_or_else(|| anyhow!("No session"))?.to_string();
        let result = f(session.clone()).await;
        let _ = self.cdp.call("Target.detachFromTarget", json!({ "sessionId": session }), None).await;
        result
    }

    pub async fn navigate(&self, target_id: &str, url: &str) -> Result<()> {
        self.with_session(target_id, |s| async move {
            self.cdp.call("Page.navigate", json!({ "url": url }), Some(&s)).await?;
            Ok(())
        })
        .await
    }

    pub async fn evaluate(&self, target_id: &str, expression: &str) -> Result<()> {
        self.with_session(target_id, |s| async move {
            self.cdp.call("Runtime.evaluate", json!({ "expression": expression }), Some(&s)).await?;
            Ok(())
        })
        .await
    }

    /// Run a script in a tab and return its (JSON) result.
    pub async fn evaluate_value(&self, target_id: &str, expression: &str) -> Result<Value> {
        self.with_session(target_id, |s| async move {
            let r = self
                .cdp
                .call("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true }), Some(&s))
                .await?;
            Ok(r["result"]["value"].clone())
        })
        .await
    }

    /// The tab a window is showing. One-tab windows need no question; otherwise ask each tab.
    pub async fn visible_tab<'a>(&self, window: &'a ChromeWindow) -> Option<&'a Tab> {
        if window.tabs.len() <= 1 {
            return window.tabs.first();
        }
        for tab in &window.tabs {
            let state = timeout(Duration::from_millis(800), self.evaluate_value(&tab.target_id, "document.visibilityState")).await;
            if let Ok(Ok(v)) = state {
                if v == "visible" {
                    return Some(tab);
                }
            }
        }
        window.tabs.first()
    }

    /// Open a tab. `background` keeps the person's current tab in front.
    pub async fn new_tab(&self, url: &str, background: bool, new_window: bool) -> Result<String> {
        let r = self
            .cdp
            .call("Target.createTarget", json!({ "url": url, "background": background, "newWindow": new_window }), None)
            .await?;
        r["targetId"].as_str().map(String::from).ok_or_else(|| anyhow!("Chrome didn't open the tab"))
    }

    /// Wait until a tab has finished loading (or the time runs out).
    pub async fn wait_loaded(&self, target_id: &str, max: Duration) -> bool {
        let start = std::time::Instant::now();
        // A new tab starts as about:blank, which is "complete" at once; wait for the real page.
        let probe = "location.href !== 'about:blank' && document.readyState === 'complete'";
        while start.elapsed() < max {
            if let Ok(Ok(v)) = timeout(Duration::from_millis(1500), self.evaluate_value(target_id, probe)).await {
                if v == true {
                    // Give scripts that fill the page a moment.
                    sleep(Duration::from_millis(400)).await;
                    return true;
                }
            }
            sleep(Duration::from_millis(300)).await;
        }
        false
    }

    /// A tab's title, address and visible text (shortened).
    pub async fn page_text(&self, target_id: &str, max_chars: usize) -> Result<String> {
        let js = format!(
            "(() => {{ const t = (document.body && document.body.innerText) || ''; return document.title + '\\n' + location.href + '\\n\\n' + t.replace(/\\n{{3,}}/g, '\\n\\n').slice(0, {max_chars}); }})()"
        );
        let v = self.evaluate_value(target_id, &js).await?;
        Ok(v.as_str().unwrap_or("").to_string())
    }

    /// PNG screenshot of what a tab shows.
    pub async fn screenshot(&self, target_id: &str) -> Result<Vec<u8>> {
        use base64::Engine;
        let data = self
            .with_session(target_id, |s| async move {
                let r = self.cdp.call("Page.captureScreenshot", json!({ "format": "png" }), Some(&s)).await?;
                Ok(r["data"].as_str().unwrap_or("").to_string())
            })
            .await?;
        base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| anyhow!("The screenshot came back damaged"))
    }

    pub async fn activate(&self, target_id: &str) -> Result<()> {
        self.cdp.call("Target.activateTarget", json!({ "targetId": target_id }), None).await?;
        Ok(())
    }

    pub async fn close_tab(&self, target_id: &str) -> Result<()> {
        self.cdp.call("Target.closeTarget", json!({ "targetId": target_id }), None).await?;
        Ok(())
    }
}
