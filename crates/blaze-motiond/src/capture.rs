//! Replay-buffer supervisor and clip saver.
//!
//! * `Recorder` owns the Niri ScreenCast session and the `blaze-capture`
//!   helper process, and starts/stops them according to the buffer policy.
//! * `execute_save` turns the newest ring segments into an MP4 without
//!   re-encoding. It runs with the daemon lock released.

use crate::screencast::ScreenCast;
use blaze_core::category::{self, Category};
use blaze_core::clips::{self, ClipBookmark, ClipSidecar, DEFAULT_FOLDER};
use blaze_core::config::Config;
use blaze_core::gpu::{self, Backend, Candidate, Selection, SystemRunner};
use blaze_core::protocol::{ActiveEncoderInfo, GpuReport};
use blaze_core::ring::{self, Ring};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const SEG_SECS: u32 = 2;

#[derive(Debug)]
pub struct SavedClip {
    pub id: String,
    pub path: String,
    pub duration_secs: u32,
}

#[derive(Clone)]
struct Chosen {
    connector: String,
    render_node: String,
    encoder: String,
    gpu_id: String,
    zero_copy: bool,
}

pub struct Recorder {
    ring_dir: PathBuf,
    clips_dir: PathBuf,
    gpu_report: Option<GpuReport>,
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
    gpu::connected_connectors(&gpu::sysfs_root())
        .into_iter()
        .find(|(g, _)| g == gpu_id)
        .map(|(_, c)| c)
}

/// Run the slow ffmpeg GPU probe (call at startup or on explicit idle refresh — never mid-game).
pub fn probe_gpu_report(cfg: &Config) -> GpuReport {
    let root = gpu::sysfs_root();
    let ctx = gpu::context(&root);
    let gpus = gpu::probe_all(&SystemRunner, gpu::enumerate(&root), &ctx, false);
    let selection = gpu::select(&gpus, &ctx, &cfg.gpu);
    GpuReport { context: ctx, gpus, selection }
}

fn choose_from_report(report: &GpuReport, cfg: &Config) -> Result<Chosen, String> {
    let mut sel: Selection = gpu::select(&report.gpus, &report.context, &cfg.gpu);
    // The capture helper only implements the VAAPI path today.
    if sel.cap.map(|c| c.backend) != Some(Backend::Vaapi) {
        let vaapi_only: Vec<Candidate> = report
            .gpus
            .iter()
            .map(|c| Candidate {
                caps: c.caps.iter().copied().filter(|x| x.backend == Backend::Vaapi).collect(),
                ..c.clone()
            })
            .collect();
        sel = gpu::select(&vaapi_only, &report.context, &cfg.gpu);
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
    let gpu = report
        .gpus
        .iter()
        .find(|c| c.gpu.id == gpu_id)
        .map(|c| c.gpu.clone())
        .ok_or("GPU vanished")?;
    let render_node = gpu.render_node.ok_or("selected GPU has no render node")?;
    let connector = connector_on(&gpu_id).ok_or("no connected output on the selected GPU")?;
    eprintln!("capture: {} on {} via {} ({})", cap.ffmpeg_encoder(), gpu_id, render_node, sel.reason);
    Ok(Chosen {
        connector,
        render_node,
        encoder: cap.ffmpeg_encoder().into(),
        gpu_id,
        zero_copy: sel.zero_copy,
    })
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

fn capture_settings_changed(a: &Config, b: &Config) -> bool {
    a.replay_buffer_sec != b.replay_buffer_sec
        || a.extended_buffer_sec != b.extended_buffer_sec
        || a.post_trigger_tail_sec != b.post_trigger_tail_sec
        || a.bitrate_kbps != b.bitrate_kbps
        || a.fps != b.fps
        || a.audio != b.audio
        || a.gpu != b.gpu
}

#[derive(Clone)]
pub struct StartSpec {
    pub gen: u64,
    pub connector: String,
    pub render_node: String,
    pub encoder: String,
    pub gpu_id: String,
    pub ring_dir: PathBuf,
    pub window: u32,
    pub bitrate_kbps: u32,
    pub fps: u32,
    pub audio_arg: String,
}

pub struct StartedHelper {
    pub gen: u64,
    pub pid: u32,
    pub screencast: ScreenCast,
    pub child: std::process::Child,
    pub keep_alive: Option<std::process::ChildStdin>,
}

/// Starts Niri ScreenCast and spawns `blaze-capture` completely OFF the daemon mutex.
pub fn spawn_helper_off_lock(spec: &StartSpec) -> Result<StartedHelper, String> {
    ring::ensure_private_dir(&spec.ring_dir).map_err(|e| format!("ring dir: {e}"))?;
    let sc = ScreenCast::start(&spec.connector)?;
    let mut cmd = Command::new(helper_path());
    cmd.args(["--node", &sc.node_id.to_string(), "--ring"])
        .arg(&spec.ring_dir)
        .args(["--seg", &SEG_SECS.to_string(), "--window", &spec.window.to_string()])
        .args(["--encoder", &spec.encoder, "--render", &spec.render_node])
        .args(["--bitrate-kbps", &spec.bitrate_kbps.to_string(), "--fps", &spec.fps.to_string()])
        .arg("--exit-on-stdin-eof")
        .args(["--audio", &spec.audio_arg])
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| format!("spawn blaze-capture: {e}"))?;
    let keep_alive = child.stdin.take();
    let pid = child.id();
    eprintln!("capture: helper started (pid {pid}) on {} [{}]", spec.connector, spec.gpu_id);
    Ok(StartedHelper { gen: spec.gen, pid, screencast: sc, child, keep_alive })
}

impl Recorder {
    pub fn new(cfg: &Config) -> Recorder {
        Recorder {
            ring_dir: blaze_core::config::default_ring_dir(),
            clips_dir: cfg.resolved_clips_dir(),
            gpu_report: None,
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
        if self.gpu_report.is_none() {
            let report = probe_gpu_report(cfg);
            self.chosen = Some(choose_from_report(&report, cfg));
            self.gpu_report = Some(report);
        }
    }

    /// Replace cached GPU report after an off-lock idle refresh.
    pub fn set_gpu_report(&mut self, report: GpuReport, cfg: &Config) {
        self.chosen = Some(choose_from_report(&report, cfg));
        self.gpu_report = Some(report);
    }

    pub fn cached_gpu_report(&self, cfg: &Config) -> Option<GpuReport> {
        self.gpu_report.as_ref().map(|r| {
            let mut copy = r.clone();
            copy.selection = gpu::select(&copy.gpus, &copy.context, &cfg.gpu);
            copy
        })
    }

    pub fn active_encoder(&self) -> Option<ActiveEncoderInfo> {
        self.chosen.as_ref()?.as_ref().ok().map(|c| ActiveEncoderInfo {
            gpu_id: c.gpu_id.clone(),
            encoder: c.encoder.clone(),
            render_node: c.render_node.clone(),
            connector: c.connector.clone(),
            zero_copy: c.zero_copy,
        })
    }

    pub fn render_node(&self) -> Option<String> {
        self.chosen.as_ref()?.as_ref().ok().map(|c| c.render_node.clone())
    }

    pub fn clips_dir(&self) -> PathBuf {
        self.clips_dir.clone()
    }

    /// Live ring buffer telemetry: `(filled_secs, total_bytes)`.
    pub fn ring_stats(&self, replay_window_secs: u32) -> (u32, u64) {
        if !self.is_recording() {
            return (0, 0);
        }
        let r = Ring::new(self.ring_dir.clone(), SEG_SECS);
        let segs = r.list();
        let secs = (segs.len() as u32).saturating_mul(SEG_SECS).min(replay_window_secs);
        let bytes: u64 = segs.iter().map(|s| s.len).sum();
        (secs, bytes)
    }

    pub fn pending_bookmarks_count(&self) -> usize {
        self.bookmarks.len()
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

    /// Fast, lock-safe config update; returns whether the supervisor should restart the helper.
    pub fn update_config_fast(&mut self, old: &Config, new: &Config) -> bool {
        self.clips_dir = new.resolved_clips_dir();
        if old.gpu != new.gpu {
            if let Some(report) = &self.gpu_report {
                self.chosen = Some(choose_from_report(report, new));
            }
        }
        self.is_recording() && capture_settings_changed(old, new)
    }

    /// Fast, lock-safe reconciliation step: stops if unneeded, or returns a `StartSpec` to spawn off-lock.
    pub fn prepare_reconcile(&mut self, wanted: bool, restart: bool, cfg: &Config) -> Option<StartSpec> {
        self.wanted = wanted;
        if !wanted {
            self.crash_looped = false;
            self.restarts = 0;
            self.stop();
            return None;
        }
        if restart && self.pid.is_some() {
            self.stop();
            self.wanted = true;
            self.crash_looped = false;
            self.restarts = 0;
        }
        if self.pid.is_some() || self.crash_looped {
            return None;
        }
        let chosen = match self.chosen.as_ref() {
            Some(Ok(c)) => c.clone(),
            Some(Err(e)) => {
                self.last_error = Some(e.clone());
                return None;
            }
            None => return None,
        };
        self.gen += 1;
        let window = cfg.extended_buffer_sec.max(cfg.replay_buffer_sec) + cfg.post_trigger_tail_sec + 2 * SEG_SECS;
        Some(StartSpec {
            gen: self.gen,
            connector: chosen.connector,
            render_node: chosen.render_node,
            encoder: chosen.encoder,
            gpu_id: chosen.gpu_id,
            ring_dir: self.ring_dir.clone(),
            window,
            bitrate_kbps: cfg.bitrate_kbps,
            fps: cfg.fps,
            audio_arg: audio_arg(cfg),
        })
    }

    /// Commit the off-lock spawn result under the lock. Kills the spawned helper if state changed mid-flight.
    pub fn commit_start(
        &mut self,
        res: Result<StartedHelper, String>,
        on_exit: impl Fn(u64, bool) + Send + 'static,
    ) {
        match res {
            Ok(mut started) => {
                if !self.wanted || started.gen != self.gen {
                    unsafe { libc::kill(started.pid as i32, libc::SIGTERM) };
                    let _ = started.child.wait();
                    return;
                }
                self.pid = Some(started.pid);
                self.screencast = Some(started.screencast);
                self.started_at = Some(Instant::now());
                self.last_error = None;
                let gen = started.gen;
                let mut child = started.child;
                let keep_alive = started.keep_alive;
                let _ = std::thread::Builder::new().name("capture-wait".into()).spawn(move || {
                    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
                    drop(keep_alive);
                    on_exit(gen, ok);
                });
            }
            Err(e) => {
                eprintln!("capture start failed: {e}");
                self.last_error = Some(e);
            }
        }
    }

    pub fn stop(&mut self) {
        self.wanted = false;
        self.gen = self.gen.wrapping_add(1); // cancel any in-flight off-lock spawn or stale exit report
        if let Some(pid) = self.pid.take() {
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
            // Give blaze-capture a brief window to flush/exit cleanly before teardown completes.
            for _ in 0..20 {
                if unsafe { libc::kill(pid as i32, 0) } != 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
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
        let encoder = self
            .chosen
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(|c| c.encoder.clone())
            .unwrap_or_else(|| "hevc_vaapi".into());
        Ok(SavePlan {
            ring: Ring::new(self.ring_dir.clone(), SEG_SECS),
            clips_dir: self.clips_dir.clone(),
            retro_secs: retro,
            tail_secs: cfg.post_trigger_tail_sec,
            game: game.map(str::to_owned),
            bookmarks: std::mem::take(&mut self.bookmarks),
            trigger_unix: unix_now(),
            encoder,
            fps: cfg.fps,
            max_storage_gb: if cfg.auto_delete_oldest { cfg.max_storage_gb } else { 0 },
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
    pub encoder: String,
    pub fps: u32,
    pub max_storage_gb: u32,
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
    let id = format!("{}_{}", slug(plan.game.as_deref().unwrap_or("desktop")), local_stamp(plan.trigger_unix));
    let ts = plan.clips_dir.join(format!(".{id}.ts"));
    let mp4 = plan.clips_dir.join(format!("{id}.mp4"));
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

    let start = plan.trigger_unix.saturating_sub(duration as u64);
    let bookmarks: Vec<ClipBookmark> = plan
        .bookmarks
        .iter()
        .filter_map(|b| {
            let off = *b as i64 - start as i64;
            (off >= 0 && off <= duration as i64).then_some(off as f64)
        })
        .enumerate()
        .map(|(i, sec)| ClipBookmark {
            id: format!("bm-{}-{i}", plan.trigger_unix),
            time_sec: sec,
            label: format!("Canlı işaret {}", i + 1),
            kind: "manual".into(),
        })
        .collect();
    let category: Option<Category> = plan.game.as_deref().map(|g| category::infer(g, &[]));
    let game_label = plan.game.as_deref().unwrap_or("Masaüstü");
    let sidecar = ClipSidecar {
        title: Some(format!("{game_label} · Son {duration} sn")),
        game: plan.game.clone(),
        category,
        saved_unix: Some(plan.trigger_unix),
        duration_secs: Some(duration as f64),
        trim_start_sec: Some(0.0),
        trim_end_sec: Some(duration as f64),
        origin: Some("hotkey".into()),
        favorite: false,
        is_edited: false,
        folder: Some(DEFAULT_FOLDER.into()),
        playback_speed: Some(1.0),
        aspect_mode: Some("16:9".into()),
        overlay_caption: String::new(),
        bookmarks_sec: Vec::new(),
        bookmarks,
        audio_tracks: clips::default_audio_tracks(),
        encoder: Some(plan.encoder),
        fps: Some(plan.fps),
        resolution: Some("1920x1080".into()),
    };
    let side = plan.clips_dir.join(format!("{id}.json"));
    let _ = clips::write_private_json(&side, &sidecar);
    let _ = std::fs::set_permissions(&mp4, std::fs::Permissions::from_mode(0o600));

    if plan.max_storage_gb > 0 {
        let removed = clips::enforce_quota(&plan.clips_dir, plan.max_storage_gb);
        if !removed.is_empty() {
            eprintln!("quota: removed {} oldest clip(s)", removed.len());
        }
    }

    Ok(SavedClip {
        id,
        path: mp4.to_string_lossy().into_owned(),
        duration_secs: duration,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_cancels_inflight_and_restart_preserves_wanted() {
        let cfg = Config::default();
        let mut rec = Recorder::new(&cfg);
        rec.chosen = Some(Ok(Chosen {
            connector: "eDP-1".into(),
            render_node: "/dev/dri/renderD128".into(),
            encoder: "hevc_vaapi".into(),
            gpu_id: "0000:00:02.0".into(),
            zero_copy: true,
        }));
        let spec1 = rec.prepare_reconcile(true, false, &cfg).expect("initial start spec");
        assert!(rec.wanted);
        let gen1 = spec1.gen;

        // Shutdown/stop while spawn is in-flight (pid still None) must bump gen and clear wanted.
        rec.stop();
        assert!(!rec.wanted);
        assert_ne!(rec.gen, gen1);

        // Simulate active recording followed by config-change restart: wanted must stay true!
        rec.pid = Some(999_999_999); // non-existent PID; kill(SIGTERM) returns ESRCH harmlessly
        let spec2 = rec.prepare_reconcile(true, true, &cfg).expect("restart start spec");
        assert!(rec.wanted, "prepare_reconcile(true, true) must preserve wanted=true after stop()");
        assert!(spec2.gen > gen1);
    }
}
