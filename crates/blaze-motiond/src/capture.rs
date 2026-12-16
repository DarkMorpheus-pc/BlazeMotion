//! Replay-buffer supervisor and clip saver.
//!
//! * `Recorder` owns the Niri ScreenCast session and the `blaze-capture`
//!   helper process, and starts/stops them according to the buffer policy.
//! * `execute_save` turns the newest ring segments into an MP4 without
//!   re-encoding. It runs with the daemon lock released.

use crate::screencast::ScreenCast;
use blaze_core::category::{self, Category};
use blaze_core::config::Config;
use blaze_core::gpu::{self, Backend, Candidate, Selection, SystemRunner};
use blaze_core::ring::{self, Ring};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SEG_SECS: u32 = 2;

#[derive(Debug)]
pub struct SavedClip {
    pub path: String,
    pub duration_secs: u32,
}

struct Chosen {
    connector: String,
    render_node: String,
    encoder: String,
    gpu_id: String,
}

pub struct Recorder {
    ring_dir: PathBuf,
    clips_dir: PathBuf,
    chosen: Option<Result<Chosen, String>>,
    screencast: Option<ScreenCast>,
    pid: Option<u32>,
    gen: u64,
    wanted: bool,
    restarts: u32,
    crash_looped: bool,
    started_at: Option<Instant>,
    last_error: Option<String>,
    bookmarks: Vec<u64>,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Niri output names equal DRM connector names (`eDP-1`); pick the first connected one on `gpu_id`.
fn connector_on(gpu_id: &str) -> Option<String> {
    gpu::connected_connectors(&gpu::sysfs_root()).into_iter().find(|(g, _)| g == gpu_id).map(|(_, c)| c)
}

fn choose(cfg: &Config) -> Result<Chosen, String> {
    let root = gpu::sysfs_root();
    let ctx = gpu::context(&root);
    let cands = gpu::probe_all(&SystemRunner, gpu::enumerate(&root), &ctx, false);
    let mut sel: Selection = gpu::select(&cands, &ctx, &cfg.gpu);
    // The capture helper only implements the VAAPI path today.
    if sel.cap.map(|c| c.backend) != Some(Backend::Vaapi) {
        let vaapi_only: Vec<Candidate> = cands
            .iter()
            .map(|c| Candidate {
                caps: c.caps.iter().copied().filter(|x| x.backend == Backend::Vaapi).collect(),
                ..c.clone()
            })
            .collect();
        sel = gpu::select(&vaapi_only, &ctx, &cfg.gpu);
    }
    let (Some(gpu_id), Some(cap)) = (sel.gpu_id.clone(), sel.cap) else {
        return Err(format!("no VAAPI encoder available ({}); NVENC capture is not implemented yet", sel.reason));
    };
    if cap.backend != Backend::Vaapi {
        return Err("selected encoder is not VAAPI; unsupported by the capture helper".into());
    }
    if !sel.zero_copy {
        return Err(format!(
            "VAAPI GPU {gpu_id} does not drive the display; cross-GPU capture is not implemented yet"
        ));
    }
    let gpu = cands.iter().find(|c| c.gpu.id == gpu_id).map(|c| c.gpu.clone()).ok_or("GPU vanished")?;
    let render_node = gpu.render_node.ok_or("selected GPU has no render node")?;
    let connector = connector_on(&gpu_id).ok_or("no connected output on the selected GPU")?;
    eprintln!("capture: {} on {} via {} ({})", cap.ffmpeg_encoder(), gpu_id, render_node, sel.reason);
    Ok(Chosen { connector, render_node, encoder: cap.ffmpeg_encoder().into(), gpu_id })
}

fn audio_arg(cfg: &Config) -> String {
    let mut v = Vec::new();
    if cfg.audio.game {
        v.push("game");
    }
    if cfg.audio.mic {
        v.push("mic");
    }
    v.join(",")
}

fn helper_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("blaze-capture")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("blaze-capture"))
}

impl Recorder {
    pub fn new(cfg: &Config) -> Recorder {
        Recorder {
            ring_dir: blaze_core::config::default_ring_dir(),
            clips_dir: cfg
                .clips_dir
                .as_ref()
                .map(PathBuf::from)
                .unwrap_or_else(blaze_core::config::default_clips_dir),
            chosen: None,
            screencast: None,
            pid: None,
            gen: 0,
            wanted: false,
            restarts: 0,
            crash_looped: false,
            started_at: None,
            last_error: None,
            bookmarks: Vec::new(),
        }
    }

    /// Probe GPUs once (slow: spawns ffmpeg). Call at startup, never mid-game.
    pub fn probe(&mut self, cfg: &Config) {
        if self.chosen.is_none() {
            self.chosen = Some(choose(cfg));
        }
    }

    pub fn state_name(&self) -> String {
        if self.pid.is_some() {
            "recording".into()
        } else if let Some(e) = &self.last_error {
            format!("failed: {e}")
        } else {
            "stopped".into()
        }
    }

    pub fn is_recording(&self) -> bool {
        self.pid.is_some()
    }

    /// Apply the buffer policy decision.
    pub fn want(&mut self, wanted: bool, cfg: &Config, on_exit: impl Fn(u64, bool) + Send + 'static) {
        self.wanted = wanted;
        if wanted {
            if self.pid.is_none() && !self.crash_looped {
                self.start(cfg, on_exit);
            }
        } else {
            self.crash_looped = false;
            self.restarts = 0;
            self.stop();
        }
    }

    fn start(&mut self, cfg: &Config, on_exit: impl Fn(u64, bool) + Send + 'static) {
        if let Err(e) = self.try_start(cfg, on_exit) {
            eprintln!("capture start failed: {e}");
            self.last_error = Some(e);
            self.screencast = None;
        }
    }

    fn try_start(&mut self, cfg: &Config, on_exit: impl Fn(u64, bool) + Send + 'static) -> Result<(), String> {
        self.probe(cfg);
        let chosen = match self.chosen.as_ref().unwrap() {
            Ok(c) => c,
            Err(e) => return Err(e.clone()),
        };
        ring::ensure_private_dir(&self.ring_dir).map_err(|e| format!("ring dir: {e}"))?;
        let sc = ScreenCast::start(&chosen.connector)?;
        let window = cfg.extended_buffer_sec.max(cfg.replay_buffer_sec) + cfg.post_trigger_tail_sec + 2 * SEG_SECS;
        let mut cmd = Command::new(helper_path());
        cmd.args(["--node", &sc.node_id.to_string(), "--ring"])
            .arg(&self.ring_dir)
            .args(["--seg", &SEG_SECS.to_string(), "--window", &window.to_string()])
            .args(["--encoder", &chosen.encoder, "--render", &chosen.render_node])
            .args(["--bitrate-kbps", &cfg.bitrate_kbps.to_string(), "--fps", &cfg.fps.to_string()])
            .arg("--exit-on-stdin-eof")
            .args(["--audio", &audio_arg(cfg)])
            // Keeping the write end open (owned by the waiter thread) tells the helper the daemon
            // is alive; if the daemon dies the pipe closes and the helper finalizes and exits.
            // (PR_SET_PDEATHSIG is tied to the *spawning thread*, which is wrong here.)
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        // Be a polite neighbour of the game: lowest-but-one CPU priority for the encoder process.
        unsafe {
            cmd.pre_exec(|| {
                libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                Ok(())
            });
        }
        let mut child = cmd.spawn().map_err(|e| format!("spawn blaze-capture: {e}"))?;
        let keep_alive = child.stdin.take(); // Child::wait() would close it
        self.gen += 1;
        let gen = self.gen;
        self.pid = Some(child.id());
        self.screencast = Some(sc);
        self.started_at = Some(Instant::now());
        self.last_error = None;
        eprintln!("capture: helper started (pid {}) on {} [{}]", child.id(), chosen.connector, chosen.gpu_id);
        std::thread::Builder::new()
            .name("capture-wait".into())
            .spawn(move || {
                let ok = child.wait().map(|s| s.success()).unwrap_or(false);
                drop(keep_alive);
                on_exit(gen, ok);
            })
            .map_err(|e| format!("spawn waiter: {e}"))?;
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(pid) = self.pid.take() {
            self.gen += 1; // the waiter's exit report is now stale
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
            eprintln!("capture: helper stopped");
        }
        self.screencast = None;
    }

    /// Helper exited. Returns a restart delay when it died unexpectedly.
    pub fn handle_exit(&mut self, gen: u64, ok: bool) -> Option<Duration> {
        if gen != self.gen {
            return None; // intentional stop
        }
        self.pid = None;
        self.screencast = None;
        if self.started_at.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
            self.restarts = 0;
        }
        self.restarts += 1;
        self.last_error = Some(format!("capture helper exited ({})", if ok { "cleanly" } else { "with error" }));
        eprintln!("capture: helper exited unexpectedly (attempt {})", self.restarts);
        if self.restarts > 5 {
            self.crash_looped = true;
            self.last_error = Some("capture helper keeps crashing; disabled until the buffer is re-enabled".into());
            return None;
        }
        self.wanted.then(|| Duration::from_secs(2 * self.restarts as u64))
    }

    pub fn add_bookmark(&mut self) -> Result<(), String> {
        if !self.is_recording() {
            return Err("replay buffer is not recording".into());
        }
        if self.bookmarks.len() < 64 {
            self.bookmarks.push(unix_now());
        }
        Ok(())
    }

    pub fn plan_save(&mut self, cfg: &Config, long: bool, game: Option<&str>) -> Result<SavePlan, String> {
        if !self.is_recording() {
            return Err(match &self.last_error {
                Some(e) => format!("replay buffer is not recording ({e})"),
                None => "replay buffer is not recording (check buffer_mode)".into(),
            });
        }
        let retro = if long { cfg.extended_buffer_sec } else { cfg.replay_buffer_sec };
        Ok(SavePlan {
            ring: Ring::new(self.ring_dir.clone(), SEG_SECS),
            clips_dir: self.clips_dir.clone(),
            retro_secs: retro,
            tail_secs: cfg.post_trigger_tail_sec,
            game: game.map(str::to_owned),
            bookmarks: std::mem::take(&mut self.bookmarks),
            trigger_unix: unix_now(),
        })
    }
}

pub struct SavePlan {
    pub ring: Ring,
    pub clips_dir: PathBuf,
    pub retro_secs: u32,
    pub tail_secs: u32,
    pub game: Option<String>,
    pub bookmarks: Vec<u64>,
    pub trigger_unix: u64,
}

fn slug(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(40).collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() { "desktop".into() } else { s }
}

fn local_stamp(unix: u64) -> String {
    unsafe {
        let t = unix as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

/// Waits for footage up to and including the trigger moment, then remuxes.
pub fn execute_save(plan: SavePlan) -> Result<SavedClip, String> {
    let list = plan.ring.list();
    let seq0 = list.last().map(|s| s.seq).ok_or("replay buffer is empty (just started?)")?;
    // The newest segment is still being written: wait until it closes so the
    // clip includes the trigger moment (plus the configured tail).
    let target = seq0 + 1 + (plan.tail_secs.div_ceil(SEG_SECS)) as u64;
    let deadline = Instant::now() + Duration::from_secs((plan.tail_secs + SEG_SECS + 3) as u64);
    while plan.ring.list().last().map(|s| s.seq).unwrap_or(0) < target && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    let segs = plan.ring.last_secs(plan.retro_secs + plan.tail_secs);
    if segs.is_empty() {
        return Err("replay buffer is empty".into());
    }
    let duration = segs.len() as u32 * SEG_SECS;

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&plan.clips_dir)
        .map_err(|e| format!("{}: {e}", plan.clips_dir.display()))?;
    let base = format!("{}_{}", slug(plan.game.as_deref().unwrap_or("desktop")), local_stamp(plan.trigger_unix));
    let ts = plan.clips_dir.join(format!(".{base}.ts"));
    let mp4 = plan.clips_dir.join(format!("{base}.mp4"));
    ring::concat(&segs, &ts).map_err(|e| format!("collect segments: {e}"))?;

    let mut cmd = Command::new("nice");
    cmd.args(["-n", "10", "ffmpeg", "-nostdin", "-v", "error", "-y", "-i"])
        .arg(&ts)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(&mp4)
        .stdin(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::umask(0o077);
            Ok(())
        });
    }
    let out = cmd.output().map_err(|e| format!("run ffmpeg: {e}"));
    let _ = std::fs::remove_file(&ts);
    let out = out?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&mp4);
        return Err(format!("ffmpeg remux failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }

    // Sidecar metadata for the library UI.
    let start = plan.trigger_unix.saturating_sub(duration as u64);
    let offsets: Vec<i64> = plan
        .bookmarks
        .iter()
        .map(|b| *b as i64 - start as i64)
        .filter(|o| *o >= 0 && *o <= duration as i64)
        .collect();
    let category: Option<Category> = plan.game.as_deref().map(|g| category::infer(g, &[]));
    let meta = serde_json::json!({
        "game": plan.game,
        "category": category,
        "saved_unix": plan.trigger_unix,
        "duration_secs": duration,
        "bookmarks_sec": offsets,
    });
    let side = plan.clips_dir.join(format!("{base}.json"));
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&side) {
        use std::io::Write;
        let _ = f.write_all(meta.to_string().as_bytes());
    }
    let _ = std::fs::set_permissions(&mp4, std::fs::Permissions::from_mode(0o600));
    Ok(SavedClip { path: mp4.to_string_lossy().into_owned(), duration_secs: duration })
}
