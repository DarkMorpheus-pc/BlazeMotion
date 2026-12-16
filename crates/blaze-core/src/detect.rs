//! Game detection from compositor window metadata.
//!
//! Event driven: it is only invoked when Niri reports a window opening or
//! changing, never on a timer, so it costs nothing while a game runs.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: u64,
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameInfo {
    /// Stable key (steam id, profile binary or normalized app_id).
    pub key: String,
    pub name: String,
    pub steam_app_id: Option<u32>,
    /// How we recognised it: "steam", "profile", "gamescope", "proc", "launcher".
    pub source: String,
}

/// User supplied rule (from `[[games]]` in config.toml).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameProfile {
    pub name: String,
    /// Matched against Niri `app_id` (case-insensitive, `.exe` stripped).
    #[serde(default)]
    pub app_ids: Vec<String>,
    #[serde(default)]
    pub steam_app_id: Option<u32>,
}

/// Access to `/proc`, abstracted so the logic is testable.
pub trait ProcInspector {
    fn cmdline(&self, pid: u32) -> Option<String>;
    fn env_var(&self, pid: u32, key: &str) -> Option<String>;
}

pub struct LinuxProc;

impl ProcInspector for LinuxProc {
    fn cmdline(&self, pid: u32) -> Option<String> {
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        Some(raw.split(|b| *b == 0).map(|p| String::from_utf8_lossy(p)).collect::<Vec<_>>().join(" "))
    }

    fn env_var(&self, pid: u32, key: &str) -> Option<String> {
        let raw = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        let prefix = format!("{key}=");
        raw.split(|b| *b == 0)
            .filter_map(|p| std::str::from_utf8(p).ok())
            .find_map(|kv| kv.strip_prefix(prefix.as_str()).map(str::to_owned))
    }
}

/// Windows that are never games (fast reject, avoids any /proc reads).
const NEVER_GAME: &[&str] = &[
    "google-chrome", "chromium", "firefox", "org.mozilla.firefox", "foot", "kitty",
    "alacritty", "antigravity", "code", "nautilus", "org.gnome.nautilus", "steam",
    "blaze-motion", "discord", "vesktop", "spotify",
];

pub fn normalize_id(s: &str) -> String {
    let l = s.trim().to_lowercase();
    l.strip_suffix(".exe").map(str::to_owned).unwrap_or(l)
}

fn clean_title(title: &str) -> String {
    title.trim().to_string()
}

fn steam_id_from_app_id(app_id: &str) -> Option<u32> {
    app_id.strip_prefix("steam_app_")?.parse().ok()
}

/// Folder after `/steamapps/common/` in a command line.
fn steam_common_dir(cmdline: &str) -> Option<String> {
    let idx = cmdline.find("/steamapps/common/")?;
    let rest = &cmdline[idx + "/steamapps/common/".len()..];
    let end = rest.find('/').unwrap_or(rest.len());
    let dir = rest[..end].trim();
    (!dir.is_empty()).then(|| dir.to_string())
}

pub fn detect(
    win: &WindowInfo,
    profiles: &[GameProfile],
    proc: &dyn ProcInspector,
) -> Option<GameInfo> {
    let app_id_raw = win.app_id.as_deref().unwrap_or("").trim();
    let app_id = normalize_id(app_id_raw);
    let title = win.title.as_deref().map(clean_title).filter(|t| !t.is_empty());

    // 1. User profiles always win.
    for p in profiles {
        let by_steam = p.steam_app_id.is_some() && p.steam_app_id == steam_id_from_app_id(&app_id);
        let by_id = !app_id.is_empty() && p.app_ids.iter().any(|a| normalize_id(a) == app_id);
        if by_steam || by_id {
            return Some(GameInfo {
                key: p.steam_app_id.map(|i| i.to_string()).unwrap_or_else(|| normalize_id(&p.name)),
                name: p.name.clone(),
                steam_app_id: p.steam_app_id,
                source: "profile".into(),
            });
        }
    }

    // 2. Steam / Proton: app_id is `steam_app_<id>`.
    if let Some(id) = steam_id_from_app_id(&app_id) {
        return Some(GameInfo {
            key: id.to_string(),
            name: title.unwrap_or_else(|| format!("Steam App {id}")),
            steam_app_id: Some(id),
            source: "steam".into(),
        });
    }

    if app_id.is_empty() || NEVER_GAME.contains(&app_id.as_str()) {
        return None;
    }

    // 3. Gamescope wraps the real game; the title is the game name.
    if app_id == "gamescope" {
        let name = title?;
        return Some(GameInfo {
            key: normalize_id(&name),
            name,
            steam_app_id: None,
            source: "gamescope".into(),
        });
    }

    // 4. Inspect the owning process once (window open only).
    let pid = win.pid?;
    for key in ["SteamAppId", "STEAM_COMPAT_APP_ID"] {
        if let Some(v) = proc.env_var(pid, key) {
            if let Ok(id) = v.parse::<u32>() {
                if id > 0 {
                    return Some(GameInfo {
                        key: id.to_string(),
                        name: title.unwrap_or_else(|| format!("Steam App {id}")),
                        steam_app_id: Some(id),
                        source: "proc".into(),
                    });
                }
            }
        }
    }
    if let Some(name) = proc.env_var(pid, "LUTRIS_GAME_NAME") {
        return Some(GameInfo {
            key: normalize_id(&name),
            name,
            steam_app_id: None,
            source: "launcher".into(),
        });
    }
    if let Some(cmd) = proc.cmdline(pid) {
        if let Some(dir) = steam_common_dir(&cmd) {
            return Some(GameInfo {
                key: normalize_id(&dir),
                name: title.unwrap_or(dir),
                steam_app_id: None,
                source: "proc".into(),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct FakeProc {
        cmd: HashMap<u32, String>,
        env: HashMap<(u32, String), String>,
    }
    impl ProcInspector for FakeProc {
        fn cmdline(&self, pid: u32) -> Option<String> {
            self.cmd.get(&pid).cloned()
        }
        fn env_var(&self, pid: u32, key: &str) -> Option<String> {
            self.env.get(&(pid, key.to_string())).cloned()
        }
    }

    fn win(app_id: &str, title: &str, pid: Option<u32>) -> WindowInfo {
        WindowInfo { id: 1, app_id: Some(app_id.into()), title: Some(title.into()), pid }
    }

    #[test]
    fn steam_app_id_is_detected() {
        let g = detect(&win("steam_app_730", "Counter-Strike 2", None), &[], &FakeProc::default()).unwrap();
        assert_eq!(g.steam_app_id, Some(730));
        assert_eq!(g.name, "Counter-Strike 2");
        assert_eq!(g.source, "steam");
    }

    #[test]
    fn browsers_are_never_games_and_skip_proc() {
        let mut p = FakeProc::default();
        p.env.insert((9, "SteamAppId".into()), "1".into());
        assert!(detect(&win("google-chrome", "x", Some(9)), &[], &p).is_none());
    }

    #[test]
    fn profile_wins_over_heuristics() {
        let prof = GameProfile { name: "My Game".into(), app_ids: vec!["MyGame.exe".into()], steam_app_id: None };
        let g = detect(&win("mygame", "whatever", None), &[prof], &FakeProc::default()).unwrap();
        assert_eq!(g.name, "My Game");
        assert_eq!(g.source, "profile");
    }

    #[test]
    fn gamescope_uses_title() {
        let g = detect(&win("gamescope", "Elden Ring", None), &[], &FakeProc::default()).unwrap();
        assert_eq!(g.name, "Elden Ring");
    }

    #[test]
    fn proc_steam_env_and_cmdline() {
        let mut p = FakeProc::default();
        p.env.insert((5, "SteamAppId".into()), "1245620".into());
        let g = detect(&win("eldenring.exe", "ELDEN RING", Some(5)), &[], &p).unwrap();
        assert_eq!(g.steam_app_id, Some(1245620));

        let mut p2 = FakeProc::default();
        p2.cmd.insert(6, "/home/u/.steam/steamapps/common/Forza Horizon 4/forza.exe".into());
        let g2 = detect(&win("forza", "", Some(6)), &[], &p2).unwrap();
        assert_eq!(g2.name, "Forza Horizon 4");
    }

    #[test]
    fn plain_app_is_not_a_game() {
        assert!(detect(&win("org.kde.dolphin", "Files", Some(3)), &[], &FakeProc::default()).is_none());
    }
}
