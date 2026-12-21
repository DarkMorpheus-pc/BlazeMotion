//! Non-blocking crystalline audio cues and lightweight desktop OSD notifications.
//!
//! Generates clean 16-bit 48 kHz mono PCM WAV cues in pure Rust (zero external
//! audio asset dependencies) and plays them asynchronously via `pw-play`
//! (PipeWire native) with fallback to `paplay`.

use blaze_core::config;
use std::f64::consts::PI;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const SAMPLE_RATE: u32 = 48_000;
static CUE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// Crisp rising two-tone chime (C6 -> E6 with subtle shimmer) when a clip is saved.
    ClipSaved,
    /// Short bright single ping (G6) when a live bookmark is dropped.
    Bookmark,
    /// Soft low double-tap on capture/save failure.
    Error,
}

impl Cue {
    fn filename(self) -> &'static str {
        match self {
            Cue::ClipSaved => "cue_clip_saved_v1.wav",
            Cue::Bookmark => "cue_bookmark_v1.wav",
            Cue::Error => "cue_error_v1.wav",
        }
    }
}

/// Synthesize a smooth harmonic tone segment into `samples` (mono i16).
fn render_tone(
    samples: &mut [f64],
    start_sec: f64,
    dur_sec: f64,
    freq_hz: f64,
    amp: f64,
    harmonic_amp: f64,
) {
    let sr = SAMPLE_RATE as f64;
    let start_idx = (start_sec * sr) as usize;
    let len = (dur_sec * sr) as usize;
    let attack = (0.008 * sr).max(1.0);
    for i in 0..len {
        let idx = start_idx + i;
        if idx >= samples.len() {
            break;
        }
        let t = i as f64 / sr;
        let progress = i as f64 / len as f64;
        // Raised-cosine fade-in + smooth exponential decay to prevent clicks.
        let env_in = if (i as f64) < attack {
            0.5 * (1.0 - (PI * (i as f64) / attack).cos())
        } else {
            1.0
        };
        let env_out = (-5.5 * progress).exp() * (1.0 - progress.powi(4));
        let env = env_in * env_out;
        let fundamental = (2.0 * PI * freq_hz * t).sin();
        let overtone = (2.0 * PI * (freq_hz * 2.0) * t).sin();
        samples[idx] += env * (amp * fundamental + harmonic_amp * overtone);
    }
}

/// Build a valid 16-bit mono 48 kHz RIFF/WAVE byte buffer for `cue`.
pub fn synthesize_wav(cue: Cue) -> Vec<u8> {
    let total_sec = match cue {
        Cue::ClipSaved => 0.27,
        Cue::Bookmark => 0.13,
        Cue::Error => 0.22,
    };
    let num_samples = (total_sec * SAMPLE_RATE as f64) as usize;
    let mut mix = vec![0.0f64; num_samples];

    match cue {
        Cue::ClipSaved => {
            // C6 (1046.5 Hz) followed quickly by E6 (1318.5 Hz) — crisp modern capture chime.
            render_tone(&mut mix, 0.00, 0.14, 1046.50, 0.34, 0.08);
            render_tone(&mut mix, 0.065, 0.20, 1318.51, 0.38, 0.09);
        }
        Cue::Bookmark => {
            // Bright G6 (1567.98 Hz) ping.
            render_tone(&mut mix, 0.00, 0.125, 1567.98, 0.34, 0.07);
        }
        Cue::Error => {
            // Soft downward double-tap (392 Hz -> 293.66 Hz).
            render_tone(&mut mix, 0.00, 0.095, 392.00, 0.30, 0.04);
            render_tone(&mut mix, 0.105, 0.11, 293.66, 0.28, 0.04);
        }
    }

    let data_bytes = (num_samples * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // Byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // Block align
    out.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());

    for s in mix {
        let clamped = s.clamp(-0.98, 0.98);
        let sample = (clamped * i16::MAX as f64).round() as i16;
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn ensure_cue_file(cue: Cue) -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(config::state_dir)
        .join("blaze-motion")
        .join("sounds");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("sound dir: {e}"))?;
    let path = dir.join(cue.filename());
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.file_type().is_symlink() && meta.is_file() && meta.len() > 44 {
            return Ok(path);
        }
        let _ = fs::remove_file(&path);
    }
    let wav = synthesize_wav(cue);
    let seq = CUE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.tmp.{}.{seq}", cue.filename(), std::process::id()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&tmp)
        .map_err(|e| format!("create cue tmp: {e}"))?;
    if let Err(e) = f.write_all(&wav) {
        drop(f);
        let _ = fs::remove_file(&tmp);
        return Err(format!("write cue: {e}"));
    }
    f.sync_all().ok();
    drop(f);
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("rename cue: {e}")
    })?;
    Ok(path)
}

/// Play `cue` asynchronously on a detached thread (never blocks the caller).
pub fn play(cue: Cue) {
    let _ = std::thread::Builder::new()
        .name("sound-cue".into())
        .spawn(move || {
            let Ok(path) = ensure_cue_file(cue) else {
                return;
            };
            // Prefer PipeWire native `pw-play`, fall back to PulseAudio `paplay`.
            let played = Command::new("pw-play")
                .args(["--volume", "0.75", "--"])
                .arg(&path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !played {
                let _ = Command::new("paplay")
                    .arg("--")
                    .arg(&path)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        });
}

/// Show a lightweight non-blocking desktop notification when a clip is saved.
pub fn notify_clip_saved(duration_secs: u32, long: bool) {
    let _ = std::thread::Builder::new()
        .name("osd-notify".into())
        .spawn(move || {
            let title = if long {
                "Blaze Motion · Uzun Klip Kaydedildi"
            } else {
                "Blaze Motion · Klip Kaydedildi"
            };
            let body = format!("Son {duration_secs} saniye başarıyla kaydedildi.");
            let _ = Command::new("notify-send")
                .args([
                    "--app-name=Blaze Motion",
                    "--icon=blaze-motion",
                    "--expire-time=2500",
                    title,
                    &body,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesized_cues_have_valid_wav_headers_and_signal() {
        for cue in [Cue::ClipSaved, Cue::Bookmark, Cue::Error] {
            let wav = synthesize_wav(cue);
            assert!(wav.len() > 4400, "WAV too short for {cue:?}");
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert_eq!(&wav[36..40], b"data");
            let peak = wav[44..]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]).abs())
                .max()
                .unwrap_or(0);
            assert!(peak > 5000, "WAV silent for {cue:?}: peak={peak}");
        }
    }
}
