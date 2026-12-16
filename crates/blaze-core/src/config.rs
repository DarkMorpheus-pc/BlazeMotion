//! Paths, config.toml and the Niri keybind file generator.

use crate::detect::GameProfile;
use crate::buffer::BufferMode;
use crate::gpu::{GpuConfig, GpuMode};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    env_dir("XDG_CONFIG_HOME", ".config").join("blaze-motion")
}
pub fn state_dir() -> PathBuf {
    env_dir("XDG_STATE_HOME", ".local/state").join("blaze-motion")
}
pub fn socket_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("blaze-motion.sock")
}

/// Per-user tmpfs ring (`$XDG_RUNTIME_DIR/blaze-motion/ring`); never a shared `/tmp`.
pub fn default_ring_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state_dir())
        .join("blaze-motion")
        .join("ring")
}

pub fn default_clips_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
        .join("Videos")
        .join("BlazeMotion")
}

fn env_dir(var: &str, home_rel: &str) -> PathBuf {
    if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    home.join(home_rel)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub action: Action,
    pub combo: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    SaveClip,
    SaveLongClip,
    AddBookmark,
}

impl Action {
    /// `blazectl` subcommand argv for the Niri bind.
    pub fn ctl_args(self) -> &'static [&'static str] {
        match self {
            Action::SaveClip => &["save-clip"],
            Action::SaveLongClip => &["save-clip", "--long"],
            Action::AddBookmark => &["bookmark"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Desktop/game audio (monitor of the default output).
    pub game: bool,
    /// Microphone (default input). Off by default for privacy.
    pub mic: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        AudioConfig { game: true, mic: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub replay_buffer_sec: u32,
    pub extended_buffer_sec: u32,
    pub post_trigger_tail_sec: u32,
    pub bitrate_kbps: u32,
    pub fps: u32,
    pub audio: AudioConfig,
    /// Where saved clips go (default `~/Videos/BlazeMotion`).
    pub clips_dir: Option<String>,
    pub hotkeys: Vec<Hotkey>,
    pub gpu: GpuConfig,
    pub buffer_mode: BufferMode,
    #[serde(rename = "games")]
    pub games: Vec<GameProfile>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            replay_buffer_sec: 30,
            extended_buffer_sec: 120,
            post_trigger_tail_sec: 0,
            bitrate_kbps: 20_000,
            fps: 60,
            audio: AudioConfig::default(),
            clips_dir: None,
            hotkeys: vec![
                Hotkey { action: Action::SaveClip, combo: "F8".into() },
                Hotkey { action: Action::SaveLongClip, combo: "SHIFT+F8".into() },
                Hotkey { action: Action::AddBookmark, combo: "F10".into() },
            ],
            gpu: GpuConfig::default(),
            buffer_mode: BufferMode::default(),
            games: Vec::new(),
        }
    }
}

impl Config {
    pub fn load() -> Result<Config, String> {
        let path = config_dir().join("config.toml");
        match std::fs::read_to_string(&path) {
            Ok(s) => Self::parse(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn parse(s: &str) -> Result<Config, String> {
        let cfg: Config = toml::from_str(s).map_err(|e| e.to_string())?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(5..=3600).contains(&self.replay_buffer_sec) {
            return Err("replay_buffer_sec must be 5..=3600".into());
        }
        if self.extended_buffer_sec < self.replay_buffer_sec || self.extended_buffer_sec > 3600 {
            return Err("extended_buffer_sec must be >= replay_buffer_sec and <= 3600".into());
        }
        if self.post_trigger_tail_sec > 15 {
            return Err("post_trigger_tail_sec must be 0..=15".into());
        }
        if !(1_000..=200_000).contains(&self.bitrate_kbps) {
            return Err("bitrate_kbps must be 1000..=200000".into());
        }
        if !(15..=240).contains(&self.fps) {
            return Err("fps must be 15..=240".into());
        }
        for g in &self.games {
            if g.name.trim().is_empty() || (g.app_ids.is_empty() && g.steam_app_id.is_none()) {
                return Err(format!("[[games]] '{}' needs a name and an app_ids or steam_app_id", g.name));
            }
        }
        if self.gpu.mode == GpuMode::Manual && self.gpu.device.is_none() {
            return Err("gpu.mode = \"manual\" requires gpu.device (PCI slot, see `blazectl gpus`)".into());
        }
        let mut seen = std::collections::HashSet::new();
        for h in &self.hotkeys {
            let norm = normalize_combo(&h.combo)?;
            if !seen.insert(norm.clone()) {
                return Err(format!("duplicate hotkey {norm}"));
            }
        }
        Ok(())
    }
}

const MODS: &[(&str, &str)] = &[("CTRL", "Ctrl"), ("ALT", "Alt"), ("SHIFT", "Shift"), ("SUPER", "Mod")];

/// Validate a combo like `shift+f8` and return Niri syntax `Shift+F8`.
pub fn normalize_combo(combo: &str) -> Result<String, String> {
    let parts: Vec<&str> = combo.split('+').map(str::trim).collect();
    let (key, mods) = parts.split_last().ok_or("empty hotkey")?;
    if key.is_empty() {
        return Err(format!("invalid hotkey '{combo}'"));
    }
    let mut out = Vec::new();
    for m in mods {
        let up = m.to_uppercase();
        let (_, niri) = MODS
            .iter()
            .find(|(k, _)| *k == up)
            .ok_or_else(|| format!("unknown modifier '{m}' in '{combo}'"))?;
        if out.contains(&niri.to_string()) {
            return Err(format!("repeated modifier in '{combo}'"));
        }
        out.push(niri.to_string());
    }
    if !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("invalid key '{key}' in '{combo}'"));
    }
    let is_fkey = key.len() >= 2
        && key.to_lowercase().starts_with('f')
        && key[1..].chars().all(|c| c.is_ascii_digit());
    let key_norm = if key.len() == 1 || is_fkey {
        key.to_uppercase()
    } else {
        let mut c = key.chars();
        let first: String = c.next().unwrap().to_uppercase().collect();
        first + &c.as_str().to_lowercase()
    };
    out.push(key_norm);
    Ok(out.join("+"))
}

/// KDL for `~/.config/niri/blaze-motion.kdl`; user adds one `include` line.
/// `allow-inhibiting=false` keeps the bind working while a fullscreen game
/// asks the compositor to inhibit shortcuts.
pub fn niri_binds_kdl(cfg: &Config) -> Result<String, String> {
    let mut out = String::from(
        "// Generated by Blaze Motion. Do not edit; regenerate with `blazectl install-binds`.\nbinds {\n",
    );
    for h in &cfg.hotkeys {
        let combo = normalize_combo(&h.combo)?;
        let args = h
            .action
            .ctl_args()
            .iter()
            .map(|a| format!("\"{a}\""))
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!(
            "    {combo} allow-inhibiting=false {{ spawn \"blazectl\" {args}; }}\n"
        ));
    }
    out.push_str("}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_normalize() {
        assert_eq!(normalize_combo("f8").unwrap(), "F8");
        assert_eq!(normalize_combo("SHIFT+F8").unwrap(), "Shift+F8");
        assert_eq!(normalize_combo("ctrl+alt+x").unwrap(), "Ctrl+Alt+X");
        assert!(normalize_combo("hyper+f8").is_err());
        assert!(normalize_combo("shift+").is_err());
        assert!(normalize_combo("ctrl+ctrl+x").is_err());
    }

    #[test]
    fn kdl_injection_attempts_are_rejected() {
        for bad in ["F8; spawn \"sh\"", "F8\"", "F8}", "F8\nF9", "ctrl+f8 }", "a b", "F8//x", "ctrl+f\\8"] {
            assert!(normalize_combo(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn default_config_is_valid_and_generates_binds() {
        let c = Config::default();
        c.validate().unwrap();
        let kdl = niri_binds_kdl(&c).unwrap();
        assert!(kdl.contains("F8 allow-inhibiting=false { spawn \"blazectl\" \"save-clip\"; }"));
        assert!(kdl.contains("Shift+F8 allow-inhibiting=false { spawn \"blazectl\" \"save-clip\" \"--long\"; }"));
        assert!(kdl.contains("F10 allow-inhibiting=false { spawn \"blazectl\" \"bookmark\"; }"));
    }

    #[test]
    fn toml_parses_custom_hotkey_and_games() {
        let c = Config::parse(
            r#"
replay_buffer_sec = 60
[[hotkeys]]
action = "save-clip"
combo = "ctrl+f9"
[[games]]
name = "Foo"
app_ids = ["foo.exe"]
"#,
        )
        .unwrap();
        assert_eq!(c.replay_buffer_sec, 60);
        assert_eq!(c.buffer_mode, BufferMode::Always);
        assert!(c.audio.game && !c.audio.mic, "mic must default to off");
        assert!(Config::parse("[audio]\nmic = true").unwrap().audio.mic);
        assert_eq!(Config::parse("buffer_mode = \"in-game\"").unwrap().buffer_mode, BufferMode::InGame);
        assert_eq!(c.hotkeys.len(), 1);
        assert_eq!(c.games[0].name, "Foo");
    }

    #[test]
    fn invalid_values_rejected() {
        assert!(Config::parse("replay_buffer_sec = 1").is_err());
        assert!(Config::parse("bitrate_kbps = 5").is_err());
        assert!(Config::parse("fps = 500").is_err());
        assert!(Config::parse("[[games]]\nname = \"x\"").is_err());
        assert!(Config::parse("[gpu]\nmode = \"manual\"").is_err());
        let ok = Config::parse("[gpu]\nmode = \"manual\"\ndevice = \"0000:01:00.0\"\ncodec = \"h264\"").unwrap();
        assert_eq!(ok.gpu.device.as_deref(), Some("0000:01:00.0"));
        assert!(Config::parse("post_trigger_tail_sec = 99").is_err());
        assert!(Config::parse(
            "[[hotkeys]]\naction=\"save-clip\"\ncombo=\"f8\"\n[[hotkeys]]\naction=\"bookmark\"\ncombo=\"F8\""
        )
        .is_err());
    }
}
