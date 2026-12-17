//! Real PipeWire audio node discovery via one-shot `pw-dump`.
//!
//! Invoked only on explicit UI request (`ListAudioNodes`) — never polled in the
//! background so it costs zero CPU while a game runs.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BusTarget {
    Game,
    Mic,
    Chat,
    Excluded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioNode {
    pub id: u32,
    pub name: String,
    pub node_name: String,
    pub binary: String,
    pub media_class: String,
    pub state: String,
    pub suggested_bus: BusTarget,
}

const CHAT_HINTS: &[&str] = &["discord", "vesktop", "teamspeak", "ts6", "mumble", "element", "zoom", "slack"];
const EXCLUDE_HINTS: &[&str] = &["spotify", "firefox", "chrome", "chromium", "vlc", "mpv", "elisa", "rhythmbox"];

fn classify_bus(media_class: &str, name: &str, binary: &str) -> BusTarget {
    if media_class == "Audio/Source" || media_class == "Stream/Input/Audio" {
        return BusTarget::Mic;
    }
    let hay = format!("{} {}", name.to_lowercase(), binary.to_lowercase());
    if CHAT_HINTS.iter().any(|k| hay.contains(k)) {
        return BusTarget::Chat;
    }
    if EXCLUDE_HINTS.iter().any(|k| hay.contains(k)) {
        return BusTarget::Excluded;
    }
    BusTarget::Game
}

/// Parse the JSON array printed by `pw-dump`.
pub fn parse_pw_dump(json: &str) -> Result<Vec<AudioNode>, String> {
    let items: Vec<Value> = serde_json::from_str(json).map_err(|e| format!("parse pw-dump: {e}"))?;
    let mut out = Vec::new();
    for obj in items {
        if obj.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Node") {
            continue;
        }
        let Some(id) = obj.get("id").and_then(Value::as_u64).map(|v| v as u32) else {
            continue;
        };
        let Some(info) = obj.get("info") else { continue };
        let Some(props) = info.get("props") else { continue };
        let mc = props.get("media.class").and_then(Value::as_str).unwrap_or("");
        if !matches!(
            mc,
            "Audio/Sink" | "Audio/Source" | "Stream/Output/Audio" | "Stream/Input/Audio"
        ) {
            continue;
        }
        let node_name = props
            .get("node.name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if node_name.starts_with("blaze-") {
            continue; // hide our own capture monitor streams
        }
        let app_name = props.get("application.name").and_then(Value::as_str);
        let desc = props.get("node.description").and_then(Value::as_str);
        let name = app_name
            .or(desc)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&node_name)
            .to_string();
        let binary = props
            .get("application.process.binary")
            .and_then(Value::as_str)
            .unwrap_or(&node_name)
            .to_string();
        let state = info.get("state").and_then(Value::as_str).unwrap_or("unknown").to_string();
        let suggested_bus = classify_bus(mc, &name, &binary);
        out.push(AudioNode {
            id,
            name,
            node_name,
            binary,
            media_class: mc.to_string(),
            state,
            suggested_bus,
        });
    }
    out.sort_by_key(|n| n.id);
    Ok(out)
}

/// Run `pw-dump` once and return the current PipeWire audio nodes.
pub fn list_nodes() -> Result<Vec<AudioNode>, String> {
    let out = std::process::Command::new("pw-dump")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("run pw-dump: {e}"))?;
    if !out.status.success() {
        return Err(format!("pw-dump failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let text = String::from_utf8(out.stdout).map_err(|e| format!("pw-dump utf8: {e}"))?;
    parse_pw_dump(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sinks_sources_and_apps_and_hides_blaze_streams() {
        let sample = r#"[
            {"id":56,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{"media.class":"Audio/Sink","node.name":"alsa_output.stereo","node.description":"Built-in Stereo"}}},
            {"id":57,"type":"PipeWire:Interface:Node","info":{"state":"idle","props":{"media.class":"Audio/Source","node.name":"alsa_input.mic","node.description":"USB Mic"}}},
            {"id":80,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{"media.class":"Stream/Output/Audio","node.name":"vesktop","application.name":"Vesktop","application.process.binary":"vesktop"}}},
            {"id":81,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{"media.class":"Stream/Output/Audio","node.name":"spotify","application.name":"Spotify","application.process.binary":"spotify"}}},
            {"id":82,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{"media.class":"Stream/Input/Audio","node.name":"blaze-audio-game","application.name":"blaze-capture"}}},
            {"id":90,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{"media.class":"Video/Source","node.name":"webcam"}}}
        ]"#;
        let nodes = parse_pw_dump(sample).unwrap();
        assert_eq!(nodes.len(), 4);
        assert_eq!(nodes[0].suggested_bus, BusTarget::Game);
        assert_eq!(nodes[1].suggested_bus, BusTarget::Mic);
        assert_eq!(nodes[2].suggested_bus, BusTarget::Chat);
        assert_eq!(nodes[3].suggested_bus, BusTarget::Excluded);
    }
}
