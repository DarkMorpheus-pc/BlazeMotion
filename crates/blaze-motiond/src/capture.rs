//! Capture backend abstraction.
//!
//! The PipeWire/VA-API ring buffer lands in the next phase. Until then the
//! daemon reports honestly that it cannot save, instead of faking a clip.

use blaze_core::detect::GameInfo;

#[derive(Debug)]
pub struct SavedClip {
    pub path: String,
    pub duration_secs: u32,
}

pub trait CaptureBackend: Send {
    fn name(&self) -> &'static str;
    fn save_clip(&mut self, retro_secs: u32, game: Option<&GameInfo>) -> Result<SavedClip, String>;
    fn add_bookmark(&mut self, game: Option<&GameInfo>) -> Result<(), String>;
}

pub struct Unavailable;

impl CaptureBackend for Unavailable {
    fn name(&self) -> &'static str {
        "unavailable"
    }
    fn save_clip(&mut self, _: u32, _: Option<&GameInfo>) -> Result<SavedClip, String> {
        Err("capture backend not implemented yet (phase 2: PipeWire + VA-API ring buffer)".into())
    }
    fn add_bookmark(&mut self, _: Option<&GameInfo>) -> Result<(), String> {
        Err("capture backend not implemented yet".into())
    }
}
