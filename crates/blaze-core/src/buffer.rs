//! When should the replay buffer be recording?

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BufferMode {
    /// Record whenever Blaze Motion runs (desktop + games).
    Always,
    /// Record only while a detected game is running (0% desktop CPU/GPU/tmpfs overhead). Default.
    #[default]
    InGame,
    /// Record only between explicit `blazectl buffer on` / `off`.
    OnDemand,
}

/// Pure decision used by the daemon on every game/user event.
pub fn buffer_wanted(mode: BufferMode, in_game: bool, on_demand_active: bool) -> bool {
    match mode {
        BufferMode::Always => true,
        BufferMode::InGame => in_game,
        BufferMode::OnDemand => on_demand_active,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truth_table() {
        use BufferMode::*;
        for (mode, in_game, od, want) in [
            (Always, false, false, true),
            (Always, true, false, true),
            (InGame, false, true, false),
            (InGame, true, false, true),
            (OnDemand, true, false, false),
            (OnDemand, false, true, true),
        ] {
            assert_eq!(buffer_wanted(mode, in_game, od), want, "{mode:?} {in_game} {od}");
        }
    }

    #[test]
    fn serde_names() {
        assert_eq!(serde_json::to_string(&BufferMode::InGame).unwrap(), "\"in-game\"");
        assert_eq!(serde_json::from_str::<BufferMode>("\"on-demand\"").unwrap(), BufferMode::OnDemand);
    }
}
