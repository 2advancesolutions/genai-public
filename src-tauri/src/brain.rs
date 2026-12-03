//! The brain: a TypeScript helper (LangGraph + Claude Opus 5.5) that runs beside the app as its
//! own small program. GENIQ sends it one JSON line per request on stdin and reads one JSON line
//! per answer on stdout.
//!
//! The helper talks to Claude through the official Anthropic SDK when an API key is saved
//! (it is kept in the system keychain), and otherwise through the Claude Code app on this
//! computer, which uses the person's own Claude login.

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex, oneshot};

const KEYCHAIN_SERVICE: &str = "com.deskmind.desktop";
const KEYCHAIN_ACCOUNT: &str = "anthropic-api-key";

type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, String>>>>>;

struct Running {
    stdin: ChildStdin,
    child: Child,
    pending: Pending,
}

pub struct Brain {
    running: Mutex<Option<Running>>,
    next: AtomicU64,
}

impl Default for Brain {
    fn default() -> Self {
        Brain { running: Mutex::new(None), next: AtomicU64::new(1) }
    }
}

/// The saved Anthropic API key, if any.
pub fn api_key() -> Option<String> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT).ok()?.get_password().ok().filter(|k| !k.trim().is_empty())
}

pub fn save_api_key(key: Option<&str>) -> Result<()> {
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)?;
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => {
            if !k.starts_with("sk-ant-") {
                bail!("That doesn't look like an Anthropic API key (they start with sk-ant-).");
            }
            entry.set_password(k)?;
        }
        None => {
            let _ = entry.delete_credential();
        }
    }
    Ok(())
}

/// The Claude Code command-line app, if it's installed in one of the usual places.
pub fn claude_cli() -> Option<PathBuf> {
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok().map(PathBuf::from);
    let mut candidates: Vec<PathBuf> = vec![];
    if let Some(h) = &home {
        candidates.push(h.join(".local/bin/claude"));
        candidates.push(h.join(".claude/local/claude"));
        candidates.push(h.join(".local/bin/claude.exe"));
        candidates.push(h.join("AppData/Roaming/npm/claude.cmd"));
    }
    candidates.push(PathBuf::from("/usr/local/bin/claude"));
    candidates.push(PathBuf::from("/opt/homebrew/bin/claude"));
    candidates.into_iter().find(|p| p.exists())
}

fn helper_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "deskmind-brain.exe" } else { "deskmind-brain" };
    // Installed app: Tauri puts the helper next to the main program.
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let p = dir.join(name);
        if p.exists() {
            return Some(p);
        }
    }
    // Development: the helper built into src-tauri/binaries.
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(format!("deskmind-brain-{}{ext}", env!("DESKMIND_TARGET")));
    dev.exists().then_some(dev)
}

impl Brain {
    /// Stop the helper; the next request starts it again (used after the API key changes).
    pub async fn restart(&self) {
        if let Some(mut r) = self.running.lock().await.take() {
            let _ = r.child.kill().await;
        }
    }

    async fn start(&self) -> Result<Running> {
        let bin = helper_binary().ok_or_else(|| anyhow!("The GENIQ brain helper is missing from this build."))?;
        let mut cmd = Command::new(bin);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        if let Some(claude) = claude_cli() {
            cmd.env("DESKMIND_CLAUDE", &claude);
        }
        // Apps opened from the Dock get a very short PATH; add the usual tool folders.
        let mut path = std::env::var("PATH").unwrap_or_default();
        if !cfg!(windows) {
            if let Ok(home) = std::env::var("HOME") {
                path = format!("{home}/.local/bin:/usr/local/bin:/opt/homebrew/bin:{path}");
            }
        }
        cmd.env("PATH", path);
        match api_key() {
            Some(k) => {
                cmd.env("ANTHROPIC_API_KEY", k);
            }
            None => {
                cmd.env_remove("ANTHROPIC_API_KEY");
            }
        }
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = cmd.spawn().context("Couldn't start the brain helper")?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow!("no stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
        let pending: Pending = Arc::new(StdMutex::new(HashMap::new()));
        let p2 = pending.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let Some(id) = v["id"].as_u64() else { continue };
                if let Some(tx) = p2.lock().ok().and_then(|mut p| p.remove(&id)) {
                    let r = if v["ok"].as_bool() == Some(true) {
                        Ok(v["result"].clone())
                    } else {
                        Err(v["error"].as_str().unwrap_or("The brain helper failed").to_string())
                    };
                    let _ = tx.send(r);
                }
            }
            if let Ok(mut p) = p2.lock() {
                for (_, tx) in p.drain() {
                    let _ = tx.send(Err("The brain helper stopped".into()));
                }
            }
        });
        Ok(Running { stdin, child, pending })
    }

    /// Send one request and wait for its answer.
    pub async fn call(&self, op: &str, payload: Value, wait: Duration) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = self.running.lock().await;
            let alive = match guard.as_mut() {
                Some(r) => matches!(r.child.try_wait(), Ok(None)),
                None => false,
            };
            if !alive {
                *guard = Some(self.start().await?);
            }
            let r = guard.as_mut().ok_or_else(|| anyhow!("brain not running"))?;
            r.pending.lock().map_err(|_| anyhow!("lock"))?.insert(id, tx);
            let mut line = json!({ "id": id, "op": op, "payload": payload }).to_string();
            line.push('\n');
            if let Err(e) = r.stdin.write_all(line.as_bytes()).await {
                *guard = None;
                bail!("Couldn't reach the brain helper: {e}");
            }
            let _ = r.stdin.flush().await;
        }
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(anyhow!(e)),
            Ok(Err(_)) => Err(anyhow!("The brain helper stopped")),
            Err(_) => Err(anyhow!("Claude took too long to answer. Try again.")),
        }
    }
}
