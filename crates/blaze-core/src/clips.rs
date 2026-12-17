//! Filesystem-backed clip library & sidecar metadata store.
//!
//! Each recorded clip lives in `clips_dir` as `<id>.mp4` (or `.mkv`/`.webm`)
//! paired with an optional `<id>.json` sidecar and `<id>.jpg` thumbnail.
//! Scanning the directory directly keeps the UI always in sync with files on
//! disk without needing an external database daemon.

use crate::category::Category;
use crate::config;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub const DEFAULT_FOLDER: &str = "Genel kayıtlar";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipBookmark {
    pub id: String,
    pub time_sec: f64,
    pub label: String,
    #[serde(default = "default_bm_kind")]
    pub kind: String,
}

fn default_bm_kind() -> String {
    "manual".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioTrackState {
    pub id: String,
    pub label: String,
    pub volume: u32,
    pub muted: bool,
}

pub fn default_audio_tracks() -> Vec<AudioTrackState> {
    vec![
        AudioTrackState { id: "game".into(), label: "Oyun sesi".into(), volume: 100, muted: false },
        AudioTrackState { id: "mic".into(), label: "Mikrofon".into(), volume: 100, muted: false },
    ]
}

/// Sidecar JSON stored as `<id>.json` alongside `<id>.mp4`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipSidecar {
    pub title: Option<String>,
    pub game: Option<String>,
    pub category: Option<Category>,
    pub saved_unix: Option<u64>,
    pub duration_secs: Option<f64>,
    pub trim_start_sec: Option<f64>,
    pub trim_end_sec: Option<f64>,
    pub origin: Option<String>,
    pub favorite: bool,
    pub is_edited: bool,
    pub folder: Option<String>,
    pub playback_speed: Option<f32>,
    pub aspect_mode: Option<String>,
    pub overlay_caption: String,
    /// Legacy compact format written by early capture saves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks_sec: Vec<i64>,
    #[serde(default)]
    pub bookmarks: Vec<ClipBookmark>,
    #[serde(default)]
    pub audio_tracks: Vec<AudioTrackState>,
    pub encoder: Option<String>,
    pub fps: Option<u32>,
    pub resolution: Option<String>,
}

/// Full clip view returned to the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipRecord {
    pub id: String,
    pub title: String,
    pub game: String,
    pub category: Option<Category>,
    pub path: String,
    pub thumbnail_path: Option<String>,
    pub duration_secs: f64,
    pub trim_start_sec: f64,
    pub trim_end_sec: f64,
    pub size_bytes: u64,
    pub saved_unix: u64,
    pub origin: String,
    pub favorite: bool,
    pub is_edited: bool,
    pub folder: String,
    pub playback_speed: f32,
    pub aspect_mode: String,
    pub overlay_caption: String,
    pub bookmarks: Vec<ClipBookmark>,
    pub audio_tracks: Vec<AudioTrackState>,
    pub encoder: String,
    pub fps: u32,
    pub resolution: String,
}

/// Partial update sent by the UI editor or library card actions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipPatch {
    pub title: Option<String>,
    pub favorite: Option<bool>,
    pub is_edited: Option<bool>,
    pub folder: Option<String>,
    pub trim_start_sec: Option<f64>,
    pub trim_end_sec: Option<f64>,
    pub playback_speed: Option<f32>,
    pub aspect_mode: Option<String>,
    pub overlay_caption: Option<String>,
    pub bookmarks: Option<Vec<ClipBookmark>>,
    pub audio_tracks: Option<Vec<AudioTrackState>>,
}

/// Strict clip id check: prevents directory traversal and hidden-file writes.
pub fn validate_clip_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("invalid clip id length".into());
    }
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(format!("invalid clip id '{id}'"));
    }
    Ok(())
}

pub fn validate_folder_name(raw: &str) -> Result<String, String> {
    let clean = raw.trim();
    if clean.is_empty() || clean.len() > 64 {
        return Err("folder name must be 1..=64 characters".into());
    }
    if clean.chars().any(|c| c.is_control()) {
        return Err("folder name contains control characters".into());
    }
    Ok(clean.to_string())
}

fn is_video_ext(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "mp4" | "mkv" | "webm")
}

fn find_video_path(clips_dir: &Path, id: &str) -> Option<PathBuf> {
    for ext in ["mp4", "mkv", "webm"] {
        let p = clips_dir.join(format!("{id}.{ext}"));
        if fs::symlink_metadata(&p).map(|m| m.is_file()).unwrap_or(false) {
            return Some(p);
        }
    }
    None
}

fn read_sidecar(clips_dir: &Path, id: &str) -> ClipSidecar {
    let p = clips_dir.join(format!("{id}.json"));
    let Ok(mut f) = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&p)
    else {
        return ClipSidecar::default();
    };
    let mut buf = Vec::new();
    use std::io::Read;
    if f.read_to_end(&mut buf).is_err() {
        return ClipSidecar::default();
    }
    serde_json::from_slice::<ClipSidecar>(&buf).unwrap_or_default()
}

/// Atomic 0600 JSON write (never follows symlinks, unique temp file per thread/call).
pub fn write_private_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let res = (|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        f.write_all(&bytes)?;
        f.flush()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn build_record(clips_dir: &Path, id: String, video_path: PathBuf) -> Option<ClipRecord> {
    let md = fs::symlink_metadata(&video_path).ok()?;
    if !md.is_file() {
        return None;
    }
    let size_bytes = md.len();
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let sc = read_sidecar(clips_dir, &id);
    let duration_secs = sc.duration_secs.unwrap_or(0.0).max(0.0);
    let trim_start_sec = sc.trim_start_sec.unwrap_or(0.0).clamp(0.0, duration_secs);
    let trim_end_sec = sc
        .trim_end_sec
        .unwrap_or(duration_secs)
        .clamp(trim_start_sec, duration_secs.max(trim_start_sec));
    let game = sc
        .game
        .filter(|g| !g.trim().is_empty())
        .unwrap_or_else(|| "Masaüstü".into());
    let title = sc
        .title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| format!("{game} · {id}"));

    let bookmarks = if !sc.bookmarks.is_empty() {
        sc.bookmarks
    } else {
        sc.bookmarks_sec
            .iter()
            .enumerate()
            .map(|(i, sec)| ClipBookmark {
                id: format!("bm-{i}"),
                time_sec: (*sec).max(0) as f64,
                label: format!("İşaret {}", i + 1),
                kind: "manual".into(),
            })
            .collect()
    };

    let thumb_path = clips_dir.join(format!("{id}.jpg"));
    let thumbnail_path = fs::symlink_metadata(&thumb_path)
        .map(|m| m.is_file())
        .unwrap_or(false)
        .then(|| thumb_path.to_string_lossy().into_owned());

    Some(ClipRecord {
        id,
        title,
        game,
        category: sc.category,
        path: video_path.to_string_lossy().into_owned(),
        thumbnail_path,
        duration_secs,
        trim_start_sec,
        trim_end_sec,
        size_bytes,
        saved_unix: sc.saved_unix.unwrap_or(mtime),
        origin: sc.origin.unwrap_or_else(|| "hotkey".into()),
        favorite: sc.favorite,
        is_edited: sc.is_edited,
        folder: sc.folder.filter(|f| !f.trim().is_empty()).unwrap_or_else(|| DEFAULT_FOLDER.into()),
        playback_speed: sc.playback_speed.unwrap_or(1.0),
        aspect_mode: sc.aspect_mode.unwrap_or_else(|| "16:9".into()),
        overlay_caption: sc.overlay_caption,
        bookmarks,
        audio_tracks: if sc.audio_tracks.is_empty() { default_audio_tracks() } else { sc.audio_tracks },
        encoder: sc.encoder.unwrap_or_else(|| "hevc_vaapi".into()),
        fps: sc.fps.unwrap_or(60),
        resolution: sc.resolution.unwrap_or_else(|| "1920x1080".into()),
    })
}

/// List all valid clips in `clips_dir`, newest first.
pub fn list_clips(clips_dir: &Path) -> Vec<ClipRecord> {
    let Ok(rd) = fs::read_dir(clips_dir) else {
        return Vec::new();
    };
    let mut clips = Vec::new();
    for entry in rd.filter_map(|e| e.ok()) {
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if !is_video_ext(ext) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if validate_clip_id(stem).is_err() {
            continue;
        }
        if let Some(rec) = build_record(clips_dir, stem.to_string(), path) {
            clips.push(rec);
        }
    }
    clips.sort_by(|a, b| b.saved_unix.cmp(&a.saved_unix).then_with(|| b.id.cmp(&a.id)));
    clips
}

/// Apply metadata edits to `<id>.json` and return the updated `ClipRecord`.
pub fn update_clip(clips_dir: &Path, id: &str, patch: ClipPatch) -> Result<ClipRecord, String> {
    validate_clip_id(id)?;
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let video = find_video_path(clips_dir, id).ok_or_else(|| format!("clip '{id}' not found"))?;
    let mut sc = read_sidecar(clips_dir, id);

    if let Some(t) = patch.title {
        let clean = t.trim();
        if clean.is_empty() || clean.len() > 160 {
            return Err("title must be 1..=160 characters".into());
        }
        sc.title = Some(clean.to_string());
    }
    if let Some(fav) = patch.favorite {
        sc.favorite = fav;
    }
    if let Some(edited) = patch.is_edited {
        sc.is_edited = edited;
    }
    if let Some(folder) = patch.folder {
        sc.folder = Some(validate_folder_name(&folder)?);
    }
    if let Some(start) = patch.trim_start_sec {
        if !start.is_finite() || start < 0.0 {
            return Err("invalid trim_start_sec".into());
        }
        sc.trim_start_sec = Some(start);
    }
    if let Some(end) = patch.trim_end_sec {
        if !end.is_finite() || end < 0.0 {
            return Err("invalid trim_end_sec".into());
        }
        sc.trim_end_sec = Some(end);
    }
    if let (Some(s), Some(e)) = (sc.trim_start_sec, sc.trim_end_sec) {
        if e < s {
            return Err("trim_end_sec cannot be less than trim_start_sec".into());
        }
    }
    if let Some(spd) = patch.playback_speed {
        if !matches!(spd, s if (s - 0.5).abs() < 0.01 || (s - 1.0).abs() < 0.01 || (s - 1.5).abs() < 0.01 || (s - 2.0).abs() < 0.01) {
            return Err("playback_speed must be 0.5, 1, 1.5, or 2".into());
        }
        sc.playback_speed = Some(spd);
    }
    if let Some(aspect) = patch.aspect_mode {
        if aspect != "16:9" && aspect != "9:16" {
            return Err("aspect_mode must be '16:9' or '9:16'".into());
        }
        sc.aspect_mode = Some(aspect);
    }
    if let Some(cap) = patch.overlay_caption {
        if cap.len() > 200 {
            return Err("overlay_caption max 200 chars".into());
        }
        sc.overlay_caption = cap;
    }
    if let Some(bms) = patch.bookmarks {
        sc.bookmarks = bms;
        sc.bookmarks_sec.clear();
    }
    if let Some(tracks) = patch.audio_tracks {
        sc.audio_tracks = tracks;
    }

    let sc_path = clips_dir.join(format!("{id}.json"));
    write_private_json(&sc_path, &sc).map_err(|e| format!("write metadata: {e}"))?;
    build_record(clips_dir, id.to_string(), video).ok_or_else(|| "failed to reload clip".into())
}

/// Delete a clip video, its sidecar JSON, and thumbnail (if present).
pub fn delete_clip(clips_dir: &Path, id: &str) -> Result<(), String> {
    validate_clip_id(id)?;
    let video = find_video_path(clips_dir, id).ok_or_else(|| format!("clip '{id}' not found"))?;
    fs::remove_file(&video).map_err(|e| format!("remove {}: {e}", video.display()))?;
    for ext in ["json", "jpg"] {
        let aux = clips_dir.join(format!("{id}.{ext}"));
        if fs::symlink_metadata(&aux).map(|m| m.is_file()).unwrap_or(false) {
            let _ = fs::remove_file(&aux);
        }
    }
    Ok(())
}

/// Enforce storage quota by removing oldest non-favorite clips first.
/// Returns the IDs of deleted clips.
pub fn enforce_quota(clips_dir: &Path, max_gb: u32) -> Vec<String> {
    if max_gb == 0 {
        return Vec::new();
    }
    let limit = (max_gb as u64) * 1024 * 1024 * 1024;
    let mut clips = list_clips(clips_dir);
    let mut total: u64 = clips.iter().map(|c| c.size_bytes).sum();
    if total <= limit {
        return Vec::new();
    }
    // Oldest first, non-favorites first.
    clips.sort_by_key(|c| (c.favorite, c.saved_unix));
    let mut removed = Vec::new();
    for c in clips {
        if total <= limit {
            break;
        }
        if c.favorite {
            break; // never auto-delete favorites
        }
        if delete_clip(clips_dir, &c.id).is_ok() {
            total = total.saturating_sub(c.size_bytes);
            removed.push(c.id);
        }
    }
    removed
}

// ---------------------------------------------------------------- folders

fn folders_file() -> PathBuf {
    config::state_dir().join("folders.json")
}

pub fn load_folders() -> Vec<String> {
    let mut list: Vec<String> = fs::read(folders_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if !list.iter().any(|f| f == DEFAULT_FOLDER) {
        list.insert(0, DEFAULT_FOLDER.into());
    }
    list
}

pub fn create_folder(raw: &str) -> Result<Vec<String>, String> {
    let name = validate_folder_name(raw)?;
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_folders();
    if list.iter().any(|f| f.eq_ignore_ascii_case(&name)) {
        return Err("Bu isimde bir klasör zaten var".into());
    }
    list.push(name);
    write_private_json(&folders_file(), &list).map_err(|e| format!("save folders: {e}"))?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bm-clips-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn lists_legacy_sidecar_and_updates_atomically() {
        let d = tmp("crud");
        fs::write(d.join("cs2_20261217.mp4"), vec![0u8; 4096]).unwrap();
        fs::write(
            d.join("cs2_20261217.json"),
            r#"{"game":"Counter-Strike 2","category":"tactical-fps","duration_secs":12,"bookmarks_sec":[7],"saved_unix":1000}"#,
        )
        .unwrap();

        let clips = list_clips(&d);
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].game, "Counter-Strike 2");
        assert_eq!(clips[0].size_bytes, 4096);
        assert_eq!(clips[0].bookmarks.len(), 1);
        assert_eq!(clips[0].bookmarks[0].time_sec, 7.0);

        let updated = update_clip(
            &d,
            "cs2_20261217",
            ClipPatch {
                title: Some("Ace on Mirage".into()),
                favorite: Some(true),
                folder: Some("Clutch".into()),
                trim_start_sec: Some(2.0),
                trim_end_sec: Some(10.0),
                aspect_mode: Some("9:16".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(updated.title, "Ace on Mirage");
        assert!(updated.favorite);
        assert_eq!(updated.folder, "Clutch");
        assert_eq!(updated.aspect_mode, "9:16");
        let mode = fs::metadata(d.join("cs2_20261217.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        delete_clip(&d, "cs2_20261217").unwrap();
        assert!(list_clips(&d).is_empty());
        assert!(!d.join("cs2_20261217.json").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_traversal_ids_and_bad_patches() {
        let d = tmp("sec");
        assert!(validate_clip_id("../etc/passwd").is_err());
        assert!(validate_clip_id(".hidden").is_err());
        assert!(validate_clip_id("a/b").is_err());
        assert!(delete_clip(&d, "../secret").is_err());

        fs::write(d.join("ok_1.mp4"), "x").unwrap();
        assert!(update_clip(
            &d,
            "ok_1",
            ClipPatch { trim_start_sec: Some(10.0), trim_end_sec: Some(5.0), ..Default::default() }
        )
        .is_err());
        assert!(update_clip(&d, "ok_1", ClipPatch { aspect_mode: Some("4:3".into()), ..Default::default() }).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn ignores_symlinked_video_files() {
        use std::os::unix::fs::symlink;
        let d = tmp("sym");
        let outside = d.join("outside.txt");
        fs::write(&outside, "secret").unwrap();
        symlink(&outside, d.join("fake_clip.mp4")).unwrap();
        assert!(list_clips(&d).is_empty());
        assert!(delete_clip(&d, "fake_clip").is_err());
        let _ = fs::remove_dir_all(&d);
    }
}
