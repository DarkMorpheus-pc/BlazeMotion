//! Real ffmpeg clip exporter (low-priority, never run while gaming).

use crate::clips::{self, ClipRecord};
use serde::{Deserialize, Serialize};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static EXPORT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportPresetId {
    #[serde(rename = "discord-10")]
    Discord10,
    #[serde(rename = "discord-25")]
    Discord25,
    ShortsVertical,
    LosslessMkv,
}

impl ExportPresetId {
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Discord10 => "discord10",
            Self::Discord25 => "discord25",
            Self::ShortsVertical => "shorts9x16",
            Self::LosslessMkv => "lossless",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::LosslessMkv => "mkv",
            _ => "mp4",
        }
    }

    pub fn target_size_mb(self) -> Option<f64> {
        match self {
            Self::Discord10 => Some(9.6),
            Self::Discord25 => Some(24.0),
            Self::ShortsVertical => Some(45.0),
            Self::LosslessMkv => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportResult {
    pub clip_id: String,
    pub preset: ExportPresetId,
    pub output_path: String,
    pub size_bytes: u64,
}

/// Parse `ffprobe -v error -select_streams a -show_entries stream=index,sample_rate,channels -of json`
/// output and return the audio-ordinal indices (`0`, `1`, ...) of top-level `"streams"` entries
/// that contain valid audio parameters (`sample_rate > 0`, `channels > 0`).
/// Reading only top-level `"streams"` avoids MPEG-TS duplicate entries inside `"programs"`.
pub fn parse_ffprobe_audio_ordinals(json: &str) -> Result<Vec<usize>, String> {
    let val = serde_json::from_str::<serde_json::Value>(json).map_err(|e| format!("parse ffprobe json: {e}"))?;
    let Some(streams) = val.get("streams").and_then(serde_json::Value::as_array) else {
        return Ok(Vec::new());
    };
    let ordinals = streams
        .iter()
        .enumerate()
        .filter_map(|(ord, s)| {
            let sr = s
                .get("sample_rate")
                .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok())))
                .unwrap_or(0);
            let ch = s
                .get("channels")
                .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok())))
                .unwrap_or(0);
            (sr > 0 && ch > 0).then_some(ord)
        })
        .collect();
    Ok(ordinals)
}

/// Probe the valid audio-ordinal indices in a media container.
/// Returns `None` if `ffprobe` fails or cannot run (so callers can distinguish probe failure from video-only).
pub fn probe_audio_stream_ordinals(path: &Path) -> Option<Vec<usize>> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a",
            "-show_entries",
            "stream=index,sample_rate,channels",
            "-of",
            "json",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_ffprobe_audio_ordinals(&String::from_utf8_lossy(&out.stdout)).ok()
}

/// Convenience helper returning how many populated audio streams exist (0 on error or video-only).
pub fn probe_audio_stream_count(path: &Path) -> usize {
    probe_audio_stream_ordinals(path).map_or(0, |v| v.len())
}

/// Compute target video bitrate in kbps for a target file size (with 160 kbps audio).
pub fn target_video_bitrate_kbps(target_mb: f64, duration_secs: f64) -> u32 {
    let dur = duration_secs.max(1.0);
    let total_kbps = (target_mb * 8.0 * 1024.0) / dur;
    let video = (total_kbps - 160.0).max(500.0);
    (video.round() as u32).clamp(500, 60_000)
}

/// Build the ffmpeg argument vector for a clip + preset (assumes 1 audio stream when not probed).
pub fn build_ffmpeg_args(
    clip: &ClipRecord,
    preset: ExportPresetId,
    out_path: &Path,
    render_node: Option<&str>,
) -> Vec<String> {
    build_ffmpeg_args_with_audio_ordinals(clip, preset, out_path, render_node, Some(&[0]))
}

/// Build the ffmpeg argument vector for a clip + preset given the probed valid audio stream ordinals.
/// When `audio_ordinals` is `None` (probe failed), maps optional `0:a:0?` instead of stripping audio.
/// When a clip has multiple separate audio tracks (e.g. Track 1 game + Track 2 mic), social/Discord
/// exports align timestamps (`aresample=async=1000`) and mix all unmuted tracks into one stereo AAC track.
pub fn build_ffmpeg_args_with_audio_ordinals(
    clip: &ClipRecord,
    preset: ExportPresetId,
    out_path: &Path,
    render_node: Option<&str>,
    audio_ordinals: Option<&[usize]>,
) -> Vec<String> {
    let mut args = vec!["-nostdin".into(), "-v".into(), "error".into(), "-y".into()];
    let trim_start = clip.trim_start_sec.max(0.0);
    let trim_end = if clip.trim_end_sec > trim_start {
        clip.trim_end_sec
    } else {
        clip.duration_secs.max(trim_start + 1.0)
    };
    let trimmed_dur = (trim_end - trim_start).max(1.0);

    if preset == ExportPresetId::LosslessMkv {
        if trim_start > 0.05 {
            args.extend(["-ss".into(), format!("{trim_start:.2}")]);
        }
        if clip.duration_secs > 0.0 && trim_end < clip.duration_secs - 0.05 {
            args.extend(["-to".into(), format!("{trim_end:.2}")]);
        }
        args.extend([
            "-i".into(),
            clip.path.clone(),
            "-map".into(),
            "0".into(),
            "-c".into(),
            "copy".into(),
            out_path.to_string_lossy().into_owned(),
        ]);
        return args;
    }

    let kbps = target_video_bitrate_kbps(preset.target_size_mb().unwrap_or(24.0), trimmed_dur);
    if let Some(node) = render_node {
        args.extend(["-vaapi_device".into(), node.to_string()]);
    }
    if trim_start > 0.05 {
        args.extend(["-ss".into(), format!("{trim_start:.2}")]);
    }
    if clip.duration_secs > 0.0 && trim_end < clip.duration_secs - 0.05 {
        args.extend(["-to".into(), format!("{trim_end:.2}")]);
    }
    args.extend(["-i".into(), clip.path.clone()]);

    let mut vf_parts: Vec<String> = Vec::new();
    if preset == ExportPresetId::ShortsVertical || clip.aspect_mode == "9:16" {
        vf_parts.push("crop=ih*9/16:ih:(iw-ih*9/16)/2:0,scale=1080:1920".into());
    }
    if render_node.is_some() {
        vf_parts.push("format=nv12,hwupload".into());
        args.extend([
            "-vf".into(),
            vf_parts.join(","),
            "-c:v".into(),
            "hevc_vaapi".into(),
        ]);
    } else {
        if !vf_parts.is_empty() {
            args.extend(["-vf".into(), vf_parts.join(",")]);
        }
        args.extend(["-c:v".into(), "libx264".into(), "-preset".into(), "veryfast".into()]);
    }
    args.extend([
        "-b:v".into(),
        format!("{kbps}k"),
        "-maxrate".into(),
        format!("{kbps}k"),
        "-bufsize".into(),
        format!("{}k", kbps * 2),
        "-map".into(),
        "0:v:0".into(),
    ]);

    // Map & mix audio streams (preserving mic + game audio in single-track exports).
    let Some(ordinals) = audio_ordinals else {
        // Probe failed: preserve optional first audio stream rather than silently stripping audio.
        args.extend([
            "-map".into(),
            "0:a:0?".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "160k".into(),
            "-movflags".into(),
            "+faststart".into(),
            out_path.to_string_lossy().into_owned(),
        ]);
        return args;
    };

    let active_tracks: Vec<(usize, f32)> = ordinals
        .iter()
        .enumerate()
        .filter_map(|(pos, &stream_ord)| {
            let state = clip.audio_tracks.get(pos);
            match state {
                Some(t) if t.muted || t.volume == 0 => None,
                Some(t) => Some((stream_ord, (t.volume.min(200) as f32) / 100.0)),
                None => Some((stream_ord, 1.0)),
            }
        })
        .collect();

    if active_tracks.is_empty() {
        args.push("-an".into());
    } else if active_tracks.len() == 1 {
        let (ord, vol) = active_tracks[0];
        if (vol - 1.0).abs() > 0.01 {
            args.extend([
                "-filter_complex".into(),
                format!("[0:a:{ord}]aresample=async=1000,volume={vol:.2}[aout]"),
                "-map".into(),
                "[aout]".into(),
            ]);
        } else {
            args.extend(["-map".into(), format!("0:a:{ord}")]);
        }
        args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "160k".into()]);
    } else {
        let mut fc_parts = Vec::new();
        let mut mix_inputs = String::new();
        for (i, (stream_ord, vol)) in active_tracks.iter().enumerate() {
            fc_parts.push(format!("[0:a:{stream_ord}]aresample=async=1000,volume={vol:.2}[a{i}]"));
            mix_inputs.push_str(&format!("[a{i}]"));
        }
        fc_parts.push(format!(
            "{mix_inputs}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,alimiter=limit=0.98[aout]",
            active_tracks.len()
        ));
        args.extend([
            "-filter_complex".into(),
            fc_parts.join(";"),
            "-map".into(),
            "[aout]".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "160k".into(),
        ]);
    }

    args.extend([
        "-movflags".into(),
        "+faststart".into(),
        out_path.to_string_lossy().into_owned(),
    ]);
    args
}

/// Run ffmpeg (nice 19) and atomically write to `<clips_dir>/exports/<id>_<preset>.<ext>` (0600, symlink-safe).
pub fn run_export(
    clips_dir: &Path,
    clip: &ClipRecord,
    preset: ExportPresetId,
    render_node: Option<&str>,
) -> Result<ExportResult, String> {
    clips::validate_clip_id(&clip.id)?;
    let export_dir = clips_dir.join("exports");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&export_dir)
        .map_err(|e| format!("create exports dir: {e}"))?;
    let md = std::fs::symlink_metadata(&export_dir).map_err(|e| format!("stat exports dir: {e}"))?;
    if !md.is_dir() {
        return Err("exports path is not a real directory".into());
    }
    let out_path = export_dir.join(format!("{}_{}.{}", clip.id, preset.suffix(), preset.ext()));
    if let Ok(omd) = std::fs::symlink_metadata(&out_path) {
        if omd.file_type().is_symlink() {
            return Err("refusing to overwrite symlink in exports directory".into());
        }
    }
    let seq = EXPORT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = export_dir.join(format!(
        ".tmp_{}_{}_{}.{}",
        clip.id,
        std::process::id(),
        seq,
        preset.ext()
    ));
    let audio_ordinals = probe_audio_stream_ordinals(Path::new(&clip.path));
    let args = build_ffmpeg_args_with_audio_ordinals(clip, preset, &tmp_path, render_node, audio_ordinals.as_deref());

    let mut cmd = Command::new("nice");
    cmd.args(["-n", "19", "ffmpeg"]).args(&args).stdin(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::umask(0o077);
            Ok(())
        });
    }
    let out = cmd.output().map_err(|e| format!("run ffmpeg: {e}"));
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
    };
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp_path);
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if msg.is_empty() {
            format!("ffmpeg export failed (exit {:?})", out.status.code())
        } else {
            format!("ffmpeg export failed: {msg}")
        });
    }
    let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
    std::fs::rename(&tmp_path, &out_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("commit export: {e}")
    })?;
    let size_bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    Ok(ExportResult {
        clip_id: clip.id.clone(),
        preset,
        output_path: out_path.to_string_lossy().into_owned(),
        size_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::default_audio_tracks;

    fn sample_clip() -> ClipRecord {
        ClipRecord {
            id: "cs2_1".into(),
            title: "Test".into(),
            game: "Counter-Strike 2".into(),
            category: None,
            path: "/tmp/cs2_1.mp4".into(),
            thumbnail_path: None,
            duration_secs: 30.0,
            trim_start_sec: 5.0,
            trim_end_sec: 20.0,
            size_bytes: 50_000_000,
            saved_unix: 100,
            origin: "hotkey".into(),
            favorite: false,
            is_edited: false,
            folder: "Genel kayıtlar".into(),
            playback_speed: 1.0,
            aspect_mode: "16:9".into(),
            overlay_caption: String::new(),
            bookmarks: vec![],
            audio_tracks: default_audio_tracks(),
            encoder: "hevc_vaapi".into(),
            fps: 60,
            resolution: "1920x1080".into(),
        }
    }

    #[test]
    fn bitrate_fits_target_and_clamps() {
        let kbps = target_video_bitrate_kbps(9.6, 15.0);
        assert!(kbps > 4500 && kbps < 5500, "got {kbps}");
        assert_eq!(target_video_bitrate_kbps(1.0, 1000.0), 500);
    }

    #[test]
    fn lossless_uses_stream_copy_and_shorts_crops_9x16() {
        let c = sample_clip();
        let a = build_ffmpeg_args(&c, ExportPresetId::LosslessMkv, Path::new("/tmp/out.mkv"), None);
        assert!(a.contains(&"copy".to_string()));
        assert!(a.contains(&"5.00".to_string()));
        assert!(a.contains(&"20.00".to_string()));

        let b = build_ffmpeg_args(
            &c,
            ExportPresetId::ShortsVertical,
            Path::new("/tmp/out.mp4"),
            Some("/dev/dri/renderD128"),
        );
        assert!(b.iter().any(|x| x.contains("crop=ih*9/16")));
        assert!(b.contains(&"hevc_vaapi".to_string()));
    }

    #[test]
    fn multitrack_export_mixes_audio_tracks_and_respects_mute() {
        let mut c = sample_clip();
        let mixed = build_ffmpeg_args_with_audio_ordinals(
            &c,
            ExportPresetId::Discord10,
            Path::new("/tmp/out.mp4"),
            None,
            Some(&[0, 1]),
        );
        assert!(mixed
            .iter()
            .any(|x| x.contains("aresample=async=1000") && x.contains("amix=inputs=2") && x.contains("normalize=0")));
        assert!(mixed.contains(&"[aout]".to_string()));

        // Muting mic (index 1) should map only game stream cleanly without amix
        c.audio_tracks[1].muted = true;
        let only_game = build_ffmpeg_args_with_audio_ordinals(
            &c,
            ExportPresetId::Discord10,
            Path::new("/tmp/out.mp4"),
            None,
            Some(&[0, 1]),
        );
        assert!(!only_game.iter().any(|x| x.contains("amix")));
        assert!(only_game.contains(&"0:a:0".to_string()));

        // Zero streams -> -an; probe failure (None) -> optional 0:a:0? (never silently strip audio)
        let silent = build_ffmpeg_args_with_audio_ordinals(
            &c,
            ExportPresetId::Discord10,
            Path::new("/tmp/out.mp4"),
            None,
            Some(&[]),
        );
        assert!(silent.contains(&"-an".to_string()));
        let probe_err = build_ffmpeg_args_with_audio_ordinals(
            &c,
            ExportPresetId::Discord10,
            Path::new("/tmp/out.mp4"),
            None,
            None,
        );
        assert!(probe_err.contains(&"0:a:0?".to_string()));

        // MPEG-TS ffprobe JSON duplicates streams inside "programs"; must only return valid top-level ordinals.
        let mpegts_json = r#"{
            "programs": [{"streams": [{"index": 1, "sample_rate": "48000", "channels": 2}, {"index": 2, "sample_rate": "48000", "channels": 2}]}],
            "streams": [
                {"index": 1, "sample_rate": "0", "channels": 0},
                {"index": 2, "sample_rate": "48000", "channels": 2},
                {"index": 3, "sample_rate": "48000", "channels": 2}
            ]
        }"#;
        assert_eq!(parse_ffprobe_audio_ordinals(mpegts_json).unwrap(), vec![1, 2]);
    }
}
