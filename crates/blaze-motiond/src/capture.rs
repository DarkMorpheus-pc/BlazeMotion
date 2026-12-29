//! Replay-buffer supervisor and clip saver.
//!
//! * `Recorder` owns the Niri ScreenCast session and the `blaze-capture`
//!   helper process, and starts/stops them according to the buffer policy.
//! * `execute_save` turns the newest ring segments into an MP4 without
//!   re-encoding. It runs with the daemon lock released.

use crate::screencast::ScreenCast;
use blaze_core::category::{self, Category};
use blaze_core::clips::{self, ClipBookmark, ClipSidecar, DEFAULT_FOLDER};
use blaze_core::config::{Config, OutputResolution};
use blaze_core::export;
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
    native_resolution: Option<String>,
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

/// Niri output names equal DRM connector names (`eDP-1`); honor preferred monitor if connected on `gpu_id`,
/// otherwise fall back to the first connected output on `gpu_id`.
fn connector_on(gpu_id: &str, preferred: Option<&str>) -> Option<(String, Option<String>)> {
    let displays = gpu::enumerate_displays(&gpu::sysfs_root());
    if let Some(want) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(d) = displays.iter().find(|d| d.gpu_id == gpu_id && d.connector == want) {
            return Some((d.connector.clone(), d.resolution.clone()));
        }
    }
    displays
        .into_iter()
        .find(|d| d.gpu_id == gpu_id)
        .map(|d| (d.connector, d.resolution))
}

fn format_effective_resolution(native: Option<&str>, pref: OutputResolution) -> String {
    if let Some(raw) = native {
        if let Some((w_s, h_s)) = raw.split_once('x') {
            if let (Ok(w), Ok(h)) = (w_s.parse::<i32>(), h_s.parse::<i32>()) {
                let (ow, oh) = pref.target_dims(w, h);
                return format!("{ow}x{oh}");
            }
        }
    }
    match pref {
        OutputResolution::P720 => "1280x720".into(),
        OutputResolution::P1440 => "2560x1440".into(),
        OutputResolution::Native | OutputResolution::P1080 => "1920x1080".into(),
    }
}

fn resolution_cli_arg(pref: OutputResolution) -> &'static str {
    match pref {
        OutputResolution::Native => "native",
        OutputResolution::P1440 => "1440p",
        OutputResolution::P1080 => "1080p",
        OutputResolution::P720 => "720p",
    }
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
    let (connector, native_resolution) = connector_on(&gpu_id, cfg.display.monitor.as_deref())
        .ok_or("no connected output on the selected GPU")?;
    eprintln!("capture: {} on {} via {} ({})", cap.ffmpeg_encoder(), gpu_id, render_node, sel.reason);
    Ok(Chosen {
        connector,
        native_resolution,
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
        // Note: `audio.separate_tracks` only affects remux in `plan_save`, never the live capture helper!
        || a.audio.game != b.audio.game
        || a.audio.mic != b.audio.mic
        || a.audio.game_device != b.audio.game_device
        || a.audio.mic_device != b.audio.mic_device
        || a.audio.game_volume_pct != b.audio.game_volume_pct
        || a.audio.mic_volume_pct != b.audio.mic_volume_pct
        || a.display != b.display
        || a.gpu != b.gpu
}

#[derive(Clone)]
pub struct StartSpec {
    pub gen: u64,
    pub connector: String,
    pub show_cursor: bool,
    pub resolution: OutputResolution,
    pub render_node: String,
    pub encoder: String,
    pub gpu_id: String,
    pub ring_dir: PathBuf,
    pub window: u32,
    pub bitrate_kbps: u32,
    pub fps: u32,
    pub audio_arg: String,
    pub game_target: Option<String>,
    pub mic_target: Option<String>,
    pub game_gain_pct: u16,
    pub mic_gain_pct: u16,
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
    let sc = ScreenCast::start(&spec.connector, spec.show_cursor)?;
    let mut cmd = Command::new(helper_path());
    cmd.args(["--node", &sc.node_id.to_string(), "--ring"])
        .arg(&spec.ring_dir)
        .args(["--seg", &SEG_SECS.to_string(), "--window", &spec.window.to_string()])
        .args(["--encoder", &spec.encoder, "--render", &spec.render_node])
        .args(["--bitrate-kbps", &spec.bitrate_kbps.to_string(), "--fps", &spec.fps.to_string()])
        .args(["--resolution", resolution_cli_arg(spec.resolution)])
        .arg("--exit-on-stdin-eof")
        .args(["--audio", &spec.audio_arg])
        .args(["--game-gain", &spec.game_gain_pct.to_string()])
        .args(["--mic-gain", &spec.mic_gain_pct.to_string()]);
    if let Some(gt) = spec.game_target.as_deref() {
        cmd.args(["--game-target", gt]);
    }
    if let Some(mt) = spec.mic_target.as_deref() {
        cmd.args(["--mic-target", mt]);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::null());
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
        if old.gpu != new.gpu || old.display.monitor != new.display.monitor {
            if let Some(report) = &self.gpu_report {
                self.chosen = Some(choose_from_report(report, new));
            }
        }
        let changed = capture_settings_changed(old, new);
        if changed && !self.is_recording() && self.wanted {
            // Invalidate any in-flight off-lock spawn so commit_start discards stale settings
            // and the queued reconcile launches with the updated config.
            self.gen = self.gen.wrapping_add(1);
        }
        (self.is_recording() || self.wanted) && changed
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
            show_cursor: cfg.display.show_cursor,
            resolution: cfg.display.resolution,
            render_node: chosen.render_node,
            encoder: chosen.encoder,
            gpu_id: chosen.gpu_id,
            ring_dir: self.ring_dir.clone(),
            window,
            bitrate_kbps: cfg.bitrate_kbps,
            fps: cfg.fps,
            audio_arg: audio_arg(cfg),
            game_target: cfg.audio.game_device.clone(),
            mic_target: cfg.audio.mic_device.clone(),
            game_gain_pct: cfg.audio.game_volume_pct,
            mic_gain_pct: cfg.audio.mic_volume_pct,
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
        let chosen_ok = self.chosen.as_ref().and_then(|r| r.as_ref().ok());
        let encoder = chosen_ok
            .map(|c| c.encoder.clone())
            .unwrap_or_else(|| "hevc_vaapi".into());
        let resolution = format_effective_resolution(
            chosen_ok.and_then(|c| c.native_resolution.as_deref()),
            cfg.display.resolution,
        );
        let mix_audio = cfg.audio.game && cfg.audio.mic && !cfg.audio.separate_tracks;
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
            resolution,
            mix_audio,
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
    pub resolution: String,
    pub mix_audio: bool,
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

/// Build ffmpeg arguments for turning the concatenated MPEG-TS ring into the final `.mp4`.
///
/// - When `mix_audio == true` and at least 2 valid audio tracks exist (Option A default: desktop + mic),
///   video is stream-copied (`-c:v copy`) while each valid audio stream is PTS-aligned (`aresample=async=1000`),
///   mixed without halving levels (`normalize=0`), and soft-limited (`alimiter=limit=0.98`) into a single
///   192 kbps AAC track so every player, browser, and Discord plays desktop + microphone together immediately.
/// - Otherwise (separate multitrack mode or <= 1 valid audio stream), `-map 0:v:0` + each valid audio stream
///   (or optional `-map 0:a?` when empty/unprobed) is stream-copied losslessly without dropping Track 2.
pub fn build_remux_args(
    ts: &std::path::Path,
    mp4: &std::path::Path,
    audio_ordinals: &[usize],
    mix_audio: bool,
) -> Vec<String> {
    let mut args = vec![
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-y".into(),
        "-i".into(),
        ts.to_string_lossy().into_owned(),
    ];
    if mix_audio && audio_ordinals.len() >= 2 {
        let mut fc_parts = Vec::new();
        let mut mix_inputs = String::new();
        for (i, &ord) in audio_ordinals.iter().enumerate() {
            fc_parts.push(format!("[0:a:{ord}]aresample=async=1000[a{i}]"));
            mix_inputs.push_str(&format!("[a{i}]"));
        }
        fc_parts.push(format!(
            "{mix_inputs}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.98[aout]",
            audio_ordinals.len()
        ));
        args.extend([
            "-filter_complex".into(),
            fc_parts.join(";"),
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "[aout]".into(),
            "-c:v".into(),
            "copy".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
            "-movflags".into(),
            "+faststart".into(),
            mp4.to_string_lossy().into_owned(),
        ]);
    } else {
        args.extend(["-map".into(), "0:v:0".into()]);
        if audio_ordinals.is_empty() {
            args.extend(["-map".into(), "0:a?".into()]);
        } else {
            for &ord in audio_ordinals {
                args.extend(["-map".into(), format!("0:a:{ord}")]);
            }
        }
        args.extend([
            "-c".into(),
            "copy".into(),
            "-movflags".into(),
            "+faststart".into(),
            mp4.to_string_lossy().into_owned(),
        ]);
    }
    args
}

fn run_ffmpeg_remux(args: &[String]) -> Result<std::process::Output, String> {
    let mut cmd = Command::new("nice");
    cmd.args(["-n", "10", "ffmpeg"]).args(args).stdin(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::umask(0o077);
            Ok(())
        });
    }
    cmd.output().map_err(|e| format!("run ffmpeg: {e}"))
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

    let audio_ordinals = export::probe_audio_stream_ordinals(&ts).unwrap_or_default();
    let primary_args = build_remux_args(&ts, &mp4, &audio_ordinals, plan.mix_audio);
    let mut out = run_ffmpeg_remux(&primary_args);
    // Fallback: if amix fails on a partial/corrupted stream, fall back to lossless multi-track copy so the clip is never lost.
    if plan.mix_audio && audio_ordinals.len() >= 2 && !out.as_ref().is_ok_and(|o| o.status.success()) {
        let _ = std::fs::remove_file(&mp4);
        let fallback_args = build_remux_args(&ts, &mp4, &audio_ordinals, false);
        out = run_ffmpeg_remux(&fallback_args);
    }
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
        resolution: Some(plan.resolution),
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
            native_resolution: Some("1920x1080".into()),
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

        // In-flight config update (wanted=true, pid=None) MUST invalidate stale gen and signal restart!
        rec.pid = None;
        rec.wanted = true;
        let pre_gen = rec.gen;
        let mut cfg_mic = cfg.clone();
        cfg_mic.audio.mic = true;
        assert!(rec.update_config_fast(&cfg, &cfg_mic));
        assert_ne!(rec.gen, pre_gen);

        // Changing ONLY audio.separate_tracks must NOT restart live capture helper (preserves ring buffer!)
        let mut cfg_sep = cfg_mic.clone();
        cfg_sep.audio.separate_tracks = true;
        assert!(!rec.update_config_fast(&cfg_mic, &cfg_sep));
    }

    #[test]
    fn remux_args_mix_by_default_and_map_all_tracks_in_separate_mode() {
        let ts = std::path::Path::new("/tmp/in.ts");
        let mp4 = std::path::Path::new("/tmp/out.mp4");

        // Option A default: align + mix game + mic into one AAC track while stream-copying video
        let mixed = build_remux_args(ts, mp4, &[0, 1], true);
        assert!(mixed.iter().any(|a| {
            a.contains("aresample=async=1000")
                && a.contains("amix=inputs=2")
                && a.contains("normalize=0")
                && a.contains("alimiter")
        }));
        assert!(mixed.contains(&"-c:v".to_string()) && mixed.contains(&"copy".to_string()));
        assert!(mixed.contains(&"[aout]".to_string()));

        // Separate tracks mode: MUST map EVERY valid audio ordinal explicitly so mic track is NOT dropped!
        let sep = build_remux_args(ts, mp4, &[0, 1], false);
        assert!(sep.contains(&"0:v:0".to_string()));
        assert!(sep.contains(&"0:a:0".to_string()));
        assert!(sep.contains(&"0:a:1".to_string()));
        assert!(!sep.iter().any(|a| a.contains("amix")));

        // Single track or silent: lossless copy
        let single = build_remux_args(ts, mp4, &[0], true);
        assert!(single.contains(&"0:a:0".to_string()));
        assert!(!single.iter().any(|a| a.contains("amix")));
        let empty = build_remux_args(ts, mp4, &[], true);
        assert!(empty.contains(&"0:a?".to_string()));
    }

    #[test]
    fn real_ffmpeg_remux_preserves_and_mixes_two_mpegts_audio_tracks() {
        let base = std::env::temp_dir().join(format!("blaze-remux-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let ts = base.join("two_tracks.ts");
        let gen = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=320x180:rate=15",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=1",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=880:sample_rate=48000:duration=1",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:a",
                "-c:v",
                "mpeg2video",
                "-c:a",
                "aac",
            ])
            .arg(&ts)
            .output();
        let Ok(gen_out) = gen else {
            let _ = std::fs::remove_dir_all(&base);
            return;
        };
        assert!(gen_out.status.success(), "generate test ts: {}", String::from_utf8_lossy(&gen_out.stderr));

        // 1. Probing MPEG-TS must report exactly 2 audio tracks (never doubled by MPEG-TS programs!)
        let ordinals = export::probe_audio_stream_ordinals(&ts).unwrap();
        assert_eq!(ordinals, vec![0, 1], "MPEG-TS probe must return ordinals [0, 1], got {ordinals:?}");

        // 2. Option A mixed mode -> produces 1 unified AAC track
        let mixed_mp4 = base.join("mixed.mp4");
        let mix_out = run_ffmpeg_remux(&build_remux_args(&ts, &mixed_mp4, &ordinals, true)).unwrap();
        assert!(mix_out.status.success(), "mix remux failed: {}", String::from_utf8_lossy(&mix_out.stderr));
        assert_eq!(export::probe_audio_stream_count(&mixed_mp4), 1);

        // 3. Option A separate-tracks mode -> preserves BOTH audio tracks (mic never dropped!)
        let sep_mp4 = base.join("separate.mp4");
        let sep_out = run_ffmpeg_remux(&build_remux_args(&ts, &sep_mp4, &ordinals, false)).unwrap();
        assert!(sep_out.status.success(), "separate remux failed: {}", String::from_utf8_lossy(&sep_out.stderr));
        assert_eq!(export::probe_audio_stream_count(&sep_mp4), 2);

        let _ = std::fs::remove_dir_all(&base);
    }
}
