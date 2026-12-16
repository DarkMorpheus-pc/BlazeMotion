//! Newline-delimited JSON protocol over a Unix socket.

use crate::session::{Event, PendingSync};
use crate::{category::Category, detect::GameInfo};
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
pub struct Status {
    pub version: String,
    pub in_game: bool,
    pub current_game: Option<GameInfo>,
    pub current_category: Option<Category>,
    pub pending_sync: Option<PendingSync>,
    pub capture_backend: String,
    pub buffer_mode: crate::buffer::BufferMode,
    /// What policy wants right now (the backend follows this).
    pub buffer_wanted: bool,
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
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"nope"}"#).is_err());
    }
}
