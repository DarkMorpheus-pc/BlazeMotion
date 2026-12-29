//! Newline-delimited JSON protocol over a Unix socket.

use crate::audio::AudioNode;
use crate::buffer::BufferMode;
use crate::category::Category;
use crate::clips::{ClipPatch, ClipRecord};
use crate::config::Config;
use crate::detect::GameInfo;
use crate::export::ExportPresetId;
use crate::gpu::{Candidate, Context as GpuContext, DisplayOutput, Selection};
use crate::session::{Event, PendingSync};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Status,
    SaveClip { #[serde(default)] long: bool },
    Bookmark,
    /// OnDemand mode: start/stop the replay buffer.
    Buffer { on: bool },
    /// Trends refresh finished; clears the pending post-game sync.
    AckSync,
    /// Keep the connection open and stream `Event`s.
    Subscribe,
    /// Play a crisp audio confirmation chime (respects PipeWire/PulseAudio).
    TestSound,
    /// Cleanly stop capture helper + ScreenCast portal and shut down `blaze-motiond`.
    Shutdown,
    // ---- Settings & system
    GetConfig,
    SetConfig { config: Config },
    GetConfigToml,
    InstallBinds,
    GetGpus { #[serde(default)] refresh: bool },
    // ---- Library & clips
    ListClips,
    UpdateClip { id: String, patch: ClipPatch },
    DeleteClip { id: String },
    ListFolders,
    CreateFolder { name: String },
    // ---- Audio, Display & Export
    ListAudioNodes,
    ListDisplays,
    ExportClip { id: String, preset: ExportPresetId },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Response {
    Ok { #[serde(default, skip_serializing_if = "Option::is_none")] data: Option<serde_json::Value> },
    Error { message: String },
}

impl Response {
    pub fn ok() -> Self { Response::Ok { data: None } }
    pub fn data(v: serde_json::Value) -> Self { Response::Ok { data: Some(v) } }
    pub fn err(m: impl Into<String>) -> Self { Response::Error { message: m.into() } }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveEncoderInfo {
    pub gpu_id: String,
    pub encoder: String,
    pub render_node: String,
    pub connector: String,
    pub zero_copy: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub in_game: bool,
    pub current_game: Option<GameInfo>,
    pub current_category: Option<Category>,
    pub pending_sync: Option<PendingSync>,
    pub capture_backend: String,
    pub buffer_mode: BufferMode,
    /// What policy wants right now (the backend follows this).
    pub buffer_wanted: bool,
    /// Live ring buffer fill in seconds (real completed segments on tmpfs).
    pub buffer_filled_secs: u32,
    pub buffer_bytes: u64,
    pub pending_bookmarks: usize,
    pub active_encoder: Option<ActiveEncoderInfo>,
    pub clips_dir: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuReport {
    pub context: GpuContext,
    pub gpus: Vec<Candidate>,
    pub selection: Selection,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryPayload {
    pub clips: Vec<ClipRecord>,
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioNodesPayload {
    pub nodes: Vec<AudioNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplaysPayload {
    pub displays: Vec<DisplayOutput>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub event: Event,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_roundtrip() {
        let r: Request = serde_json::from_str(r#"{"cmd":"save_clip","long":true}"#).unwrap();
        assert_eq!(r, Request::SaveClip { long: true });
        let r: Request = serde_json::from_str(r#"{"cmd":"save_clip"}"#).unwrap();
        assert_eq!(r, Request::SaveClip { long: false });
        let r: Request = serde_json::from_str(r#"{"cmd":"list_clips"}"#).unwrap();
        assert_eq!(r, Request::ListClips);
        let r: Request = serde_json::from_str(r#"{"cmd":"get_gpus"}"#).unwrap();
        assert_eq!(r, Request::GetGpus { refresh: false });
        let r: Request = serde_json::from_str(r#"{"cmd":"export_clip","id":"clip_1","preset":"discord-10"}"#).unwrap();
        assert_eq!(r, Request::ExportClip { id: "clip_1".into(), preset: ExportPresetId::Discord10 });
        assert_eq!(serde_json::from_str::<Request>(r#"{"cmd":"test_sound"}"#).unwrap(), Request::TestSound);
        assert_eq!(serde_json::from_str::<Request>(r#"{"cmd":"list_displays"}"#).unwrap(), Request::ListDisplays);
        assert_eq!(serde_json::from_str::<Request>(r#"{"cmd":"shutdown"}"#).unwrap(), Request::Shutdown);
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"nope"}"#).is_err());
    }
}
