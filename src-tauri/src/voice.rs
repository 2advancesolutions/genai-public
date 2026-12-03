//! Talk to GENIQ: record from the microphone, then turn speech into text on this computer
//! with Whisper (whisper.cpp, English "base" model, downloaded once, about 148 MB).
//! Audio never leaves the computer; only the typed-out question goes to Claude.

use anyhow::{Context, Result, anyhow, bail};
use serde_json::json;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use tauri::{AppHandle, Emitter};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub const MODEL_FILE: &str = "ggml-base.en.bin";
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin";
const MIN_MODEL_BYTES: u64 = 100_000_000;
const RATE: u32 = 16_000;

struct Recording {
    stop: mpsc::Sender<()>,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    channels: u16,
    thread: JoinHandle<()>,
}

#[derive(Default)]
pub struct Voice {
    recording: Mutex<Option<Recording>>,
    whisper: Mutex<Option<Arc<WhisperContext>>>,
    /// Hands-free mode: stops the listening thread when dropped or told to.
    hands_free: Mutex<Option<mpsc::Sender<()>>>,
}

/// Whisper sometimes "hears" these in silence or noise; never send them as questions.
const NOT_SPEECH: &[&str] = &["thank you", "thanks for watching", "you", "bye", "okay", "hmm", "so"];

fn is_speech(text: &str) -> bool {
    let t = text.trim().trim_end_matches(['.', '!', '?']).to_lowercase();
    !t.is_empty() && !NOT_SPEECH.contains(&t.as_str())
}

enum VadEvent {
    Nothing,
    /// Someone started talking.
    Started,
    /// They stopped; here is everything they said (with a little audio from just before).
    Finished(Vec<f32>),
    /// A click or cough, not a sentence.
    TooShort,
}

/// Voice activity detection by loudness: a sentence starts after ~120 ms above the background
/// level, and ends after ~900 ms of quiet (or 25 s). The background level adapts while quiet.
struct Vad {
    rate: u32,
    frame: usize,
    floor: f32,
    in_speech: bool,
    loud_ms: u32,
    quiet_ms: u32,
    pre_roll: std::collections::VecDeque<Vec<f32>>,
    utterance: Vec<f32>,
}

impl Vad {
    fn new(rate: u32) -> Self {
        Self { rate, frame: ((rate as usize) * 30 / 1000).max(1), floor: 0.004, in_speech: false, loud_ms: 0, quiet_ms: 0, pre_roll: Default::default(), utterance: vec![] }
    }

    /// Forget anything half-heard. True when something was being heard.
    fn reset(&mut self) -> bool {
        let was = self.in_speech;
        self.in_speech = false;
        self.loud_ms = 0;
        self.quiet_ms = 0;
        self.utterance.clear();
        self.pre_roll.clear();
        was
    }

    /// Feed one 30 ms frame of mono audio.
    fn push(&mut self, f: &[f32]) -> VadEvent {
        let rms = (f.iter().map(|x| x * x).sum::<f32>() / f.len().max(1) as f32).sqrt();
        let threshold = (self.floor * 3.5).max(0.012);
        if !self.in_speech {
            self.floor = self.floor * 0.97 + rms.min(0.05) * 0.03;
            self.pre_roll.push_back(f.to_vec());
            if self.pre_roll.len() > 10 {
                self.pre_roll.pop_front();
            }
            if rms > threshold {
                self.loud_ms += 30;
                if self.loud_ms >= 120 {
                    self.in_speech = true;
                    self.quiet_ms = 0;
                    self.utterance = self.pre_roll.drain(..).flatten().collect();
                    return VadEvent::Started;
                }
            } else {
                self.loud_ms = 0;
            }
            return VadEvent::Nothing;
        }
        self.utterance.extend_from_slice(f);
        if rms > threshold {
            self.quiet_ms = 0;
        } else {
            self.quiet_ms += 30;
        }
        let seconds = self.utterance.len() as f32 / self.rate as f32;
        if self.quiet_ms >= 900 || seconds > 25.0 {
            self.in_speech = false;
            self.loud_ms = 0;
            let audio = std::mem::take(&mut self.utterance);
            // At least ~0.7 s, not counting the trailing quiet.
            return if seconds - self.quiet_ms as f32 / 1000.0 >= 0.4 && seconds >= 0.7 { VadEvent::Finished(audio) } else { VadEvent::TooShort };
        }
        VadEvent::Nothing
    }
}

impl Voice {
    pub fn is_hands_free(&self) -> bool {
        self.hands_free.lock().map(|h| h.is_some()).unwrap_or(false)
    }

    /// Hands-free: keep the microphone on, find each spoken sentence (voice activity: loud enough
    /// for a moment, then about a second of quiet), turn it into text, and emit "voice-heard".
    /// Listening pauses while GENIQ is speaking so it never hears itself.
    pub fn hands_free_start(&self, app: AppHandle, data_dir: PathBuf) -> Result<()> {
        let mut slot = self.hands_free.lock().map_err(|_| anyhow!("busy"))?;
        if slot.is_some() {
            return Ok(());
        }
        if !model_ready(&data_dir) {
            bail!("The voice model isn't downloaded yet.");
        }
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<(), String>>();
        std::thread::spawn(move || {
            let buf = Arc::new(Mutex::new(Vec::<f32>::new()));
            let open = || -> std::result::Result<(cpal::Stream, u32, u16), String> {
                let device = cpal::default_host().default_input_device().ok_or("No microphone was found.")?;
                let supported = device.default_input_config().map_err(|e| format!("The microphone isn't available: {e}"))?;
                let config = supported.config();
                let err = |e| log::warn!("microphone: {e}");
                let b = buf.clone();
                let stream = match supported.sample_format() {
                    cpal::SampleFormat::F32 => device.build_input_stream(config.clone(), move |d: &[f32], _: &_| b.lock().unwrap().extend_from_slice(d), err, None),
                    cpal::SampleFormat::I16 => device.build_input_stream(
                        config.clone(),
                        move |d: &[i16], _: &_| b.lock().unwrap().extend(d.iter().map(|s| *s as f32 / 32768.0)),
                        err,
                        None,
                    ),
                    other => return Err(format!("Unsupported microphone format: {other:?}")),
                }
                .map_err(|e| format!("Couldn't open the microphone: {e}"))?;
                stream.play().map_err(|e| format!("Couldn't start the microphone: {e}"))?;
                Ok((stream, config.sample_rate, config.channels))
            };
            let (stream, rate, channels) = match open() {
                Ok(v) => {
                    let _ = ready_tx.send(Ok(()));
                    v
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let state = |s: &str| {
                let _ = app.emit("voice-state", json!({ "state": s }));
            };
            state("listening");
            let mut vad = Vad::new(rate);
            let mut pending: Vec<f32> = vec![];
            let mut muted_until = std::time::Instant::now();
            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
                let raw = std::mem::take(&mut *buf.lock().unwrap());
                // Don't listen while GENIQ talks (and a moment after), so it never hears itself.
                if deskmind_platform::is_speaking() {
                    muted_until = std::time::Instant::now() + std::time::Duration::from_millis(600);
                }
                if std::time::Instant::now() < muted_until {
                    if vad.reset() {
                        state("listening");
                    }
                    pending.clear();
                    continue;
                }
                pending.extend(mono(&raw, channels));
                while pending.len() >= vad.frame {
                    let f: Vec<f32> = pending.drain(..vad.frame).collect();
                    match vad.push(&f) {
                        VadEvent::Started => state("hearing"),
                        VadEvent::Finished(utterance) => {
                            let audio = resample(&utterance, rate, RATE);
                            state("thinking");
                            use tauri::Manager;
                            let v = app.state::<crate::layout::AppState>();
                            match v.voice.transcribe(&v.data_dir, &audio) {
                                Ok(text) if is_speech(&text) => {
                                    let _ = app.emit("voice-heard", json!({ "text": text }));
                                }
                                _ => {}
                            }
                            state("listening");
                        }
                        VadEvent::TooShort => state("listening"),
                        VadEvent::Nothing => {}
                    }
                }
            }
            drop(stream);
            state("off");
        });
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| anyhow!("The microphone didn't start."))?
            .map_err(|e| anyhow!(e))?;
        *slot = Some(stop_tx);
        Ok(())
    }

    pub fn hands_free_stop(&self) {
        if let Some(tx) = self.hands_free.lock().ok().and_then(|mut h| h.take()) {
            let _ = tx.send(());
        }
    }
}

pub fn model_path(data_dir: &Path) -> PathBuf {
    data_dir.join("models").join(MODEL_FILE)
}

pub fn model_ready(data_dir: &Path) -> bool {
    std::fs::metadata(model_path(data_dir)).map(|m| m.len() >= MIN_MODEL_BYTES).unwrap_or(false)
}

/// Download the speech model once, reporting progress to the screens.
pub async fn download_model(app: &AppHandle, data_dir: &Path) -> Result<()> {
    if model_ready(data_dir) {
        return Ok(());
    }
    let dir = data_dir.join("models");
    std::fs::create_dir_all(&dir)?;
    let part = dir.join(format!("{MODEL_FILE}.part"));
    let resp = reqwest::get(MODEL_URL).await.context("Couldn't reach the model download")?;
    if !resp.status().is_success() {
        bail!("The model download failed ({})", resp.status());
    }
    let total = resp.content_length().unwrap_or(147_964_211);
    let mut file = tokio::fs::File::create(&part).await?;
    let mut got: u64 = 0;
    let mut last_emit = 0u64;
    let mut stream = resp.bytes_stream();
    use tokio::io::AsyncWriteExt;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("The download stopped")?;
        file.write_all(&chunk).await?;
        got += chunk.len() as u64;
        if got - last_emit > 2_000_000 || got == total {
            last_emit = got;
            let _ = app.emit("voice-progress", serde_json::json!({ "received": got, "total": total }));
        }
    }
    file.flush().await?;
    drop(file);
    if got < MIN_MODEL_BYTES {
        let _ = std::fs::remove_file(&part);
        bail!("The model download was incomplete.");
    }
    std::fs::rename(&part, model_path(data_dir))?;
    Ok(())
}

impl Voice {
    pub fn is_recording(&self) -> bool {
        self.recording.lock().map(|r| r.is_some()).unwrap_or(false)
    }

    /// Start listening on the default microphone.
    pub fn start(&self) -> Result<()> {
        let mut slot = self.recording.lock().map_err(|_| anyhow!("busy"))?;
        if slot.is_some() {
            return Ok(());
        }
        let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity(RATE as usize * 30)));
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<(u32, u16), String>>();
        let buf = samples.clone();
        // The audio stream lives on its own thread (it can't move between threads on every system).
        let thread = std::thread::spawn(move || {
            let run = || -> std::result::Result<cpal::Stream, String> {
                let device = cpal::default_host().default_input_device().ok_or("No microphone was found.")?;
                let supported = device.default_input_config().map_err(|e| format!("The microphone isn't available: {e}"))?;
                let config = supported.config();
                let err = |e| log::warn!("microphone: {e}");
                let stream = match supported.sample_format() {
                    cpal::SampleFormat::F32 => {
                        let b = buf.clone();
                        device.build_input_stream(config.clone(), move |d: &[f32], _: &_| b.lock().unwrap().extend_from_slice(d), err, None)
                    }
                    cpal::SampleFormat::I16 => {
                        let b = buf.clone();
                        device.build_input_stream(
                            config.clone(),
                            move |d: &[i16], _: &_| b.lock().unwrap().extend(d.iter().map(|s| *s as f32 / 32768.0)),
                            err,
                            None,
                        )
                    }
                    cpal::SampleFormat::I32 => {
                        let b = buf.clone();
                        device.build_input_stream(
                            config.clone(),
                            move |d: &[i32], _: &_| b.lock().unwrap().extend(d.iter().map(|s| *s as f32 / 2147483648.0)),
                            err,
                            None,
                        )
                    }
                    other => return Err(format!("Unsupported microphone format: {other:?}")),
                }
                .map_err(|e| format!("Couldn't open the microphone: {e}"))?;
                stream.play().map_err(|e| format!("Couldn't start the microphone: {e}"))?;
                let _ = ready_tx.send(Ok((config.sample_rate, config.channels)));
                Ok(stream)
            };
            match run() {
                Ok(stream) => {
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        });
        let (rate, channels) = ready_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| anyhow!("The microphone didn't start."))?
            .map_err(|e| anyhow!(e))?;
        *slot = Some(Recording { stop: stop_tx, samples, rate, channels, thread });
        Ok(())
    }

    /// Stop listening. Returns 16 kHz mono audio.
    pub fn stop(&self) -> Result<Vec<f32>> {
        let rec = self.recording.lock().map_err(|_| anyhow!("busy"))?.take().ok_or_else(|| anyhow!("Not listening."))?;
        let _ = rec.stop.send(());
        let _ = rec.thread.join();
        let raw = std::mem::take(&mut *rec.samples.lock().map_err(|_| anyhow!("busy"))?);
        Ok(resample(&mono(&raw, rec.channels), rec.rate, RATE))
    }

    /// Speech to text with Whisper. Blocking; call from a worker thread.
    pub fn transcribe(&self, data_dir: &Path, audio: &[f32]) -> Result<String> {
        if audio.len() < (RATE as usize) / 3 {
            return Ok(String::new());
        }
        let ctx = {
            let mut w = self.whisper.lock().map_err(|_| anyhow!("busy"))?;
            if w.is_none() {
                let path = model_path(data_dir);
                if !model_ready(data_dir) {
                    bail!("The voice model isn't downloaded yet.");
                }
                let ctx = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
                    .map_err(|e| anyhow!("Couldn't load the voice model: {e:?}"))?;
                *w = Some(Arc::new(ctx));
            }
            w.as_ref().unwrap().clone()
        };
        let mut state = ctx.create_state().map_err(|e| anyhow!("{e:?}"))?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("en"));
        params.set_n_threads(std::thread::available_parallelism().map(|n| n.get().min(8) as i32).unwrap_or(4));
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_special(false);
        params.set_print_timestamps(false);
        params.set_no_context(true);
        params.set_suppress_blank(true);
        state.full(params, audio).map_err(|e| anyhow!("Couldn't understand the audio: {e:?}"))?;
        let text: String = state.as_iter().filter_map(|s| s.to_str_lossy().ok().map(|t| t.to_string())).collect();
        Ok(clean(&text))
    }
}

fn mono(raw: &[f32], channels: u16) -> Vec<f32> {
    if channels <= 1 {
        return raw.to_vec();
    }
    raw.chunks(channels as usize).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect()
}

fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || x.is_empty() {
        return x.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = (x.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * ratio;
            let j = pos as usize;
            let frac = (pos - j as f64) as f32;
            let a = x[j.min(x.len() - 1)];
            let b = x[(j + 1).min(x.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

/// Remove Whisper's non-speech markers like [BLANK_AUDIO] or (music).
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for ch in text.chars() {
        match ch {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_helpers() {
        assert_eq!(mono(&[1.0, 3.0, 2.0, 4.0], 2), vec![2.0, 3.0]);
        assert_eq!(resample(&[0.0; 48_000], 48_000, 16_000).len(), 16_000);
        assert_eq!(clean(" [BLANK_AUDIO] Hello  there (music) "), "Hello there");
    }

    #[test]
    fn vad_finds_one_sentence_and_ignores_clicks() {
        let rate = 16_000;
        let tone = |secs: f32, amp: f32| (0..(secs * rate as f32) as usize).map(|i| amp * (i as f32 * 0.07).sin()).collect::<Vec<f32>>();
        let noise = |secs: f32| (0..(secs * rate as f32) as usize).map(|i| 0.002 * ((i * 7919 % 97) as f32 / 97.0 - 0.5)).collect::<Vec<f32>>();
        // quiet room, a 60 ms click, quiet, 1.5 s of "speech", 1.2 s quiet
        let audio: Vec<f32> = [noise(1.0), tone(0.06, 0.3), noise(1.0), tone(1.5, 0.2), noise(1.2)].concat();
        let mut vad = Vad::new(rate);
        let (mut started, mut finished, mut lengths) = (0, 0, vec![]);
        for f in audio.chunks(vad.frame) {
            match vad.push(f) {
                VadEvent::Started => started += 1,
                VadEvent::Finished(u) => {
                    finished += 1;
                    lengths.push(u.len() as f32 / rate as f32)
                }
                _ => {}
            }
        }
        assert_eq!((started, finished), (1, 1), "the click must not count");
        assert!(lengths[0] > 1.5 && lengths[0] < 3.0, "sentence length {lengths:?}");
        assert!(!is_speech(" Thank you. ") && !is_speech("you") && is_speech("What time is it?"));
    }

    /// Hands-free end to end: speech surrounded by silence goes through the voice detector, then
    /// Whisper. Needs the model downloaded.
    #[test]
    #[ignore = "needs the Whisper model and macOS say"]
    fn hands_free_hears_a_sentence() {
        let data = PathBuf::from(std::env::var("DESKMIND_DATA").expect("DESKMIND_DATA"));
        let wav = std::env::temp_dir().join("deskmind-handsfree-test.wav");
        assert!(std::process::Command::new("/usr/bin/say")
            .args(["-o", wav.to_str().unwrap(), "--file-format=WAVE", "--data-format=LEI16@16000", "Find the price of a PS5 at Best Buy."])
            .status()
            .unwrap()
            .success());
        let bytes = std::fs::read(&wav).unwrap();
        let at = bytes.windows(4).position(|w| w == b"data").expect("data chunk") + 8;
        let speech: Vec<f32> = bytes[at..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
        let quiet = vec![0.0005f32; 16_000 * 3 / 2];
        let audio: Vec<f32> = [quiet.clone(), speech, quiet].concat();
        let mut vad = Vad::new(16_000);
        let mut heard = vec![];
        for f in audio.chunks(vad.frame) {
            if let VadEvent::Finished(u) = vad.push(f) {
                heard.push(Voice::default().transcribe(&data, &u).unwrap());
            }
        }
        println!("heard: {heard:?}");
        assert_eq!(heard.len(), 1, "exactly one sentence");
        assert!(heard[0].to_lowercase().contains("best buy"));
    }

    /// Speak a sentence with the macOS voice, then transcribe it. Needs the model downloaded.
    #[test]
    #[ignore = "needs the Whisper model and macOS say"]
    fn whisper_understands_speech() {
        let data = PathBuf::from(std::env::var("DESKMIND_DATA").expect("DESKMIND_DATA"));
        let wav = std::env::temp_dir().join("deskmind-voice-test.wav");
        let ok = std::process::Command::new("/usr/bin/say")
            .args(["-o", wav.to_str().unwrap(), "--file-format=WAVE", "--data-format=LEI16@16000", "What does admin do in the morning?"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let bytes = std::fs::read(&wav).unwrap();
        // 16-bit samples follow the "data" chunk header
        let at = bytes.windows(4).position(|w| w == b"data").expect("data chunk") + 8;
        let pcm: Vec<f32> = bytes[at..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
        let text = Voice::default().transcribe(&data, &pcm).unwrap();
        println!("heard: {text}");
        assert!(text.to_lowercase().contains("admin"));
    }
}
