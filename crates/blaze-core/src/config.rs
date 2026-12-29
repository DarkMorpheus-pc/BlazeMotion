//! Paths, config.toml and the Niri keybind file generator.

use crate::detect::GameProfile;
use crate::buffer::BufferMode;
use crate::gpu::{GpuConfig, GpuMode};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn config_dir() -> PathBuf {
    env_dir("XDG_CONFIG_HOME", ".config").join("blaze-motion")
}
pub fn state_dir() -> PathBuf {
    env_dir("XDG_STATE_HOME", ".local/state").join("blaze-motion")
}
pub fn socket_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(state_dir);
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

fn default_audio_gain() -> u16 {
    100
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Desktop/game audio (monitor of the selected or default output).
    pub game: bool,
    /// Microphone (selected or default input). Off by default for privacy.
    pub mic: bool,
    /// Specific PipeWire sink `node.name` for desktop/game audio (`None` = system default output).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_device: Option<String>,
    /// Specific PipeWire source `node.name` for microphone (`None` = system default input).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_device: Option<String>,
    /// Desktop/game audio gain in percent (`0..=200`, default `100`).
    #[serde(default = "default_audio_gain")]
    pub game_volume_pct: u16,
    /// Microphone gain in percent (`0..=200`, default `100`).
    #[serde(default = "default_audio_gain")]
    pub mic_volume_pct: u16,
    /// When `false` (default), desktop + mic are mixed into one stereo AAC track at clip save
    /// so every player/browser/Discord plays both voices immediately.
    /// When `true`, tracks are preserved as separate AAC streams (`-map 0`) for multitrack editing.
    #[serde(default)]
    pub separate_tracks: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        AudioConfig {
            game: true,
            mic: false,
            game_device: None,
            mic_device: None,
            game_volume_pct: 100,
            mic_volume_pct: 100,
            separate_tracks: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputResolution {
    /// Record at the monitor's native resolution without scaling.
    #[default]
    Native,
    #[serde(rename = "1440p")]
    P1440,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
}

impl OutputResolution {
    pub fn max_height(self) -> Option<i32> {
        match self {
            Self::Native => None,
            Self::P1440 => Some(1440),
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
        }
    }

    /// Compute aspect-preserving, even-aligned output dimensions without ever upscaling.
    pub fn target_dims(self, src_w: i32, src_h: i32) -> (i32, i32) {
        let base_w = (src_w.max(2)) & !1;
        let base_h = (src_h.max(2)) & !1;
        let Some(cap_h) = self.max_height() else {
            return (base_w, base_h);
        };
        if base_h <= cap_h {
            return (base_w, base_h);
        }
        let out_h = cap_h & !1;
        let scaled_w = ((src_w as i64 * out_h as i64) / src_h.max(1) as i64) as i32;
        let out_w = (scaled_w.max(2)) & !1;
        (out_w, out_h)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    /// DRM connector name (e.g. `"eDP-1"`, `"DP-1"`). `None` = auto-pick first connected monitor on encoder GPU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    /// Output resolution cap (`native`, `1440p`, `1080p`, `720p`).
    #[serde(default)]
    pub resolution: OutputResolution,
    /// Show mouse cursor in recordings (`true` = embedded cursor, `false` = hidden).
    #[serde(default = "default_true")]
    pub show_cursor: bool,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        DisplayConfig {
            monitor: None,
            resolution: OutputResolution::Native,
            show_cursor: true,
        }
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
    pub display: DisplayConfig,
    /// Where saved clips go (default `~/Videos/BlazeMotion`).
    pub clips_dir: Option<String>,
    /// Maximum total size of saved clips in GB (0 = unlimited).
    pub max_storage_gb: u32,
    pub auto_delete_oldest: bool,
    pub osd_enabled: bool,
    pub osd_corner: String,
    pub osd_sound_cue: bool,
    /// When true (default), closing the Blaze Motion UI stops `blaze-capture` and `blaze-motiond`
    /// completely for 0% background CPU/GPU/RAM/Mic/Screen overhead on older PCs.
    pub stop_on_window_close: bool,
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
            display: DisplayConfig::default(),
            clips_dir: None,
            max_storage_gb: 50,
            auto_delete_oldest: true,
            osd_enabled: true,
            osd_corner: "top-right".into(),
            osd_sound_cue: true,
            stop_on_window_close: true,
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

/// Hard safety limit on the tmpfs replay ring to prevent OOM (4 GiB).
pub const MAX_RING_RAM_MB: u64 = 4096;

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

    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|e| format!("serialize config: {e}"))
    }

    /// Persist `config.toml` atomically with mode 0600 inside a 0700 directory.
    pub fn save(&self) -> Result<PathBuf, String> {
        self.validate()?;
        let body = self.to_toml()?;
        let dir = config_dir();
        let path = dir.join("config.toml");
        write_private_text(&path, &body)?;
        Ok(path)
    }

    pub fn resolved_clips_dir(&self) -> PathBuf {
        match self.clips_dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) if raw == "~" || raw.starts_with("~/") => {
                let home = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("/"));
                if raw == "~" {
                    home
                } else {
                    home.join(&raw[2..])
                }
            }
            Some(raw) => PathBuf::from(raw),
            None => default_clips_dir(),
        }
    }

    /// Estimated RAM needed by the ring buffer in MB (worst case: extended window + tail).
    pub fn estimated_ring_ram_mb(&self) -> u64 {
        let secs = self.extended_buffer_sec.max(self.replay_buffer_sec) as u64 + self.post_trigger_tail_sec as u64;
        // (kbps * 1000 / 8) bytes/sec * secs / (1024 * 1024)
        (secs * self.bitrate_kbps as u64 * 125) / (1024 * 1024)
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
        let ram_mb = self.estimated_ring_ram_mb();
        if ram_mb > MAX_RING_RAM_MB {
            return Err(format!(
                "ring buffer needs ~{ram_mb} MB RAM, exceeding the {MAX_RING_RAM_MB} MB safety cap (lower extended_buffer_sec or bitrate_kbps)"
            ));
        }
        if self.max_storage_gb > 10_000 {
            return Err("max_storage_gb must be 0..=10000".into());
        }
        if let Some(raw) = &self.clips_dir {
            validate_clips_dir(raw)?;
        }
        if !matches!(
            self.osd_corner.as_str(),
            "top-right" | "top-left" | "bottom-right" | "bottom-left"
        ) {
            return Err(format!("invalid osd_corner '{}'", self.osd_corner));
        }
        for g in &self.games {
            if g.name.trim().is_empty() || (g.app_ids.is_empty() && g.steam_app_id.is_none()) {
                return Err(format!("[[games]] '{}' needs a name and an app_ids or steam_app_id", g.name));
            }
        }
        if self.gpu.mode == GpuMode::Manual && self.gpu.device.is_none() {
            return Err("gpu.mode = \"manual\" requires gpu.device (PCI slot, see `blazectl gpus`)".into());
        }
        if self.audio.game_volume_pct > 200 || self.audio.mic_volume_pct > 200 {
            return Err("audio volume percent must be 0..=200".into());
        }
        for (field, dev) in [
            ("audio.game_device", &self.audio.game_device),
            ("audio.mic_device", &self.audio.mic_device),
        ] {
            if let Some(name) = dev {
                if name.len() > 256 || name.chars().any(|c| c.is_control() || c == '\0') {
                    return Err(format!("invalid {field} device name"));
                }
            }
        }
        if let Some(mon) = &self.display.monitor {
            let trimmed = mon.trim();
            if trimmed.is_empty()
                || trimmed.len() > 64
                || !trimmed
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                return Err(format!("invalid display.monitor '{mon}'"));
            }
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

/// KDL for `~/.config/niri/blaze-motion.kdl`; `allow-inhibiting=false` keeps the bind
/// working while a fullscreen game asks the compositor to inhibit shortcuts.
pub fn niri_binds_kdl_with_bin(cfg: &Config, blazectl_bin: &str) -> Result<String, String> {
    if blazectl_bin.is_empty()
        || blazectl_bin.chars().any(|c| c.is_control() || c == '"' || c == '\\')
    {
        return Err("invalid blazectl executable path".into());
    }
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
            "    {combo} allow-inhibiting=false {{ spawn \"{blazectl_bin}\" {args}; }}\n"
        ));
    }
    out.push_str("}\n");
    Ok(out)
}

/// KDL for `~/.config/niri/blaze-motion.kdl` using `"blazectl"` from `PATH`.
pub fn niri_binds_kdl(cfg: &Config) -> Result<String, String> {
    niri_binds_kdl_with_bin(cfg, "blazectl")
}

/// Validate `clips_dir`: must be an absolute or `~/...` subdirectory (no flag injection, no `..`, not `/` or bare `~`).
pub fn validate_clips_dir(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("clips_dir cannot be empty".into());
    }
    if trimmed.chars().any(|c| c.is_control() || c == '\0') {
        return Err("clips_dir contains control characters".into());
    }
    if !(trimmed.starts_with('/') || trimmed.starts_with("~/")) {
        return Err("clips_dir must be an absolute path or start with '~/'" .into());
    }
    let rel_part = trimmed.strip_prefix("~/").unwrap_or(trimmed);
    if std::path::Path::new(rel_part)
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("clips_dir cannot contain '..' components".into());
    }
    let clean_no_slash = trimmed.trim_end_matches('/');
    if clean_no_slash.is_empty() || clean_no_slash == "~" {
        return Err("clips_dir must point to a dedicated subdirectory, not '/' or '~'".into());
    }
    let home = std::env::var_os("HOME").map(|h| h.to_string_lossy().trim_end_matches('/').to_string());
    if let Some(h) = home {
        if !h.is_empty() && clean_no_slash == h {
            return Err("clips_dir must point to a dedicated subdirectory, not your home root".into());
        }
    }
    Ok(())
}

static CFG_TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn write_private_text(path: &std::path::Path, body: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = path.parent().ok_or("missing parent directory")?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let seq = CFG_TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".tmp.{}.{seq}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.flush()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("save {}: {e}", path.display()));
    }
    Ok(())
}

fn resolve_blazectl_bin() -> String {
    if Path::new("/usr/bin/blazectl").is_file() {
        return "/usr/bin/blazectl".to_string();
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("blazectl");
            if sibling.is_file() {
                return sibling.to_string_lossy().into_owned();
            }
        }
    }
    "blazectl".to_string()
}

/// Ensure an existing user Niri config (`~/.config/solarui/niri.kdl` or standalone
/// `~/.config/niri/config.kdl`) includes `"blaze-motion.kdl"` so global hotkeys
/// actually register even on upgraded pre-5.11 profiles.
fn ensure_niri_includes_blaze_motion(cfg_path: &Path) -> Result<(), String> {
    let Ok(meta) = std::fs::symlink_metadata(cfg_path) else {
        return Ok(());
    };
    // Skip symlinks (e.g. ~/.config/niri/config.kdl -> ../solarui/niri.kdl) so we only patch the real target file.
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(cfg_path)
        .map_err(|e| format!("read {}: {e}", cfg_path.display()))?;
    if raw.contains("blaze-motion.kdl") {
        return Ok(());
    }
    let mut updated = raw;
    if !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str("\n// Blaze Motion global hotkeys\ninclude optional=true \"blaze-motion.kdl\"\n");
    write_private_text(cfg_path, &updated)
}

/// Write `blaze-motion.kdl` atomically (0600, symlink-safe) for both SolarUI
/// (`~/.config/solarui/blaze-motion.kdl` on BlazeOS) and standard Niri
/// (`~/.config/niri/blaze-motion.kdl`), and ensure the active Niri config
/// includes `"blaze-motion.kdl"`, returning the primary path.
pub fn install_niri_binds_into_with_bin(
    cfg: &Config,
    xdg_config_root: &Path,
    solarui_system_present: bool,
    blazectl_bin: &str,
) -> Result<PathBuf, String> {
    let kdl = niri_binds_kdl_with_bin(cfg, blazectl_bin)?;
    let solarui_dir = xdg_config_root.join("solarui");
    let niri_dir = xdg_config_root.join("niri");
    let niri_path = niri_dir.join("blaze-motion.kdl");
    write_private_text(&niri_path, &kdl)?;
    let _ = ensure_niri_includes_blaze_motion(&niri_dir.join("config.kdl"));
    if solarui_system_present || solarui_dir.is_dir() {
        let solarui_path = solarui_dir.join("blaze-motion.kdl");
        write_private_text(&solarui_path, &kdl)?;
        let _ = ensure_niri_includes_blaze_motion(&solarui_dir.join("niri.kdl"));
        return Ok(solarui_path);
    }
    Ok(niri_path)
}

/// Write `blaze-motion.kdl` atomically (0600, symlink-safe) for both SolarUI
/// (`~/.config/solarui/blaze-motion.kdl` on BlazeOS) and standard Niri
/// (`~/.config/niri/blaze-motion.kdl`), returning the primary path.
pub fn install_niri_binds_into(
    cfg: &Config,
    xdg_config_root: &Path,
    solarui_system_present: bool,
) -> Result<PathBuf, String> {
    install_niri_binds_into_with_bin(cfg, xdg_config_root, solarui_system_present, "blazectl")
}

/// Write `~/.config/solarui/blaze-motion.kdl` (when SolarUI is present) and
/// `~/.config/niri/blaze-motion.kdl` atomically (0600, symlink-safe) from `cfg.hotkeys`.
pub fn install_niri_binds(cfg: &Config) -> Result<PathBuf, String> {
    let root = env_dir("XDG_CONFIG_HOME", ".config");
    let bin = resolve_blazectl_bin();
    install_niri_binds_into_with_bin(cfg, &root, Path::new("/etc/solarui/niri.kdl").exists(), &bin)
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
        assert_eq!(c.buffer_mode, BufferMode::InGame);
        assert!(c.audio.game && !c.audio.mic, "mic must default to off");
        assert!(Config::parse("[audio]\nmic = true").unwrap().audio.mic);
        assert_eq!(Config::parse("buffer_mode = \"always\"").unwrap().buffer_mode, BufferMode::Always);
        assert_eq!(Config::parse("buffer_mode = \"in-game\"").unwrap().buffer_mode, BufferMode::InGame);
        assert_eq!(c.hotkeys.len(), 1);
        assert_eq!(c.games[0].name, "Foo");
    }

    #[test]
    fn install_niri_binds_writes_solarui_and_niri_paths() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!(
            "blaze-motion-binds-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let cfg = Config::default();

        // 1. Standalone Niri (no solarui dir, solarui_system_present=false)
        let p_niri = install_niri_binds_into(&cfg, &base, false).unwrap();
        assert_eq!(p_niri, base.join("niri/blaze-motion.kdl"));
        assert!(!base.join("solarui/blaze-motion.kdl").exists());
        assert_eq!(std::fs::symlink_metadata(&p_niri).unwrap().permissions().mode() & 0o777, 0o600);

        // 2. BlazeOS SolarUI present via /etc/solarui/niri.kdl even before ~/.config/solarui exists
        let p_sys = install_niri_binds_into(&cfg, &base, true).unwrap();
        assert_eq!(p_sys, base.join("solarui/blaze-motion.kdl"));
        assert!(base.join("solarui/blaze-motion.kdl").is_file());
        assert_eq!(std::fs::symlink_metadata(&p_sys).unwrap().permissions().mode() & 0o777, 0o600);

        // 3. Symlink planted at destination is atomically replaced without following it
        let victim = base.join("victim.txt");
        std::fs::write(&victim, "KEEP").unwrap();
        std::fs::remove_file(&p_sys).unwrap();
        std::os::unix::fs::symlink(&victim, &p_sys).unwrap();
        let p_replaced = install_niri_binds_into(&cfg, &base, false).unwrap();
        assert_eq!(p_replaced, p_sys);
        assert!(!std::fs::symlink_metadata(&p_replaced).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "KEEP");

        // 4. Existing solarui/niri.kdl without include gets include optional=true "blaze-motion.kdl" appended once
        let solarui_niri = base.join("solarui/niri.kdl");
        std::fs::write(&solarui_niri, "binds {\n    Mod+Return { spawn \"foot\"; }\n}\n").unwrap();
        install_niri_binds_into(&cfg, &base, true).unwrap();
        let body = std::fs::read_to_string(&solarui_niri).unwrap();
        assert!(body.contains("include optional=true \"blaze-motion.kdl\""));
        install_niri_binds_into(&cfg, &base, true).unwrap();
        let body2 = std::fs::read_to_string(&solarui_niri).unwrap();
        assert_eq!(body, body2);

        let _ = std::fs::remove_dir_all(&base);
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
        assert!(Config::parse("osd_corner = \"center\"").is_err());
        assert!(Config::parse("clips_dir = \"-flag\"").is_err());
        assert!(Config::parse("clips_dir = \"/\"").is_err());
        assert!(Config::parse("clips_dir = \"~/../etc\"").is_err());
        assert!(Config::parse("clips_dir = \"~/Videos/BlazeMotion\"").is_ok());
        // 3600s at 20 Mbps (~8.6 GB) exceeds the 4 GiB tmpfs ring safety cap
        assert!(Config::parse("extended_buffer_sec = 3600\nbitrate_kbps = 20000").is_err());
        assert!(Config::parse(
            "[[hotkeys]]\naction=\"save-clip\"\ncombo=\"f8\"\n[[hotkeys]]\naction=\"bookmark\"\ncombo=\"F8\""
        )
        .is_err());
        assert!(Config::parse("[audio]\nmic_volume_pct = 250").is_err());
        assert!(Config::parse("[audio]\ngame_volume_pct = 201").is_err());
        assert!(Config::parse("[display]\nmonitor = \"eDP-1;rm\"").is_err());
        assert!(Config::parse("[display]\nmonitor = \"\"").is_err());
    }

    #[test]
    fn audio_and_display_settings_parse_and_scale_aspect_ratio() {
        let cfg = Config::parse(
            r#"
[audio]
game = true
mic = true
game_device = "alsa_output.pci-0000_00_1f.3.analog-stereo"
mic_device = "bluez_input.8E:96:64:4E:77:97"
game_volume_pct = 85
mic_volume_pct = 130
separate_tracks = true

[display]
monitor = "eDP-1"
resolution = "720p"
show_cursor = false
"#,
        )
        .unwrap();
        assert!(cfg.audio.mic);
        assert_eq!(cfg.audio.game_volume_pct, 85);
        assert_eq!(cfg.audio.mic_volume_pct, 130);
        assert!(cfg.audio.separate_tracks);
        assert_eq!(cfg.audio.mic_device.as_deref(), Some("bluez_input.8E:96:64:4E:77:97"));
        assert_eq!(cfg.display.monitor.as_deref(), Some("eDP-1"));
        assert_eq!(cfg.display.resolution, OutputResolution::P720);
        assert!(!cfg.display.show_cursor);

        // Scaling preserves aspect ratio, keeps even dims, and never upscales
        assert_eq!(OutputResolution::Native.target_dims(1920, 1080), (1920, 1080));
        assert_eq!(OutputResolution::P720.target_dims(1920, 1080), (1280, 720));
        assert_eq!(OutputResolution::P1080.target_dims(2560, 1440), (1920, 1080));
        assert_eq!(OutputResolution::P1440.target_dims(1920, 1080), (1920, 1080));
        assert_eq!(OutputResolution::P720.target_dims(1920, 1200), (1152, 720));
    }
}
