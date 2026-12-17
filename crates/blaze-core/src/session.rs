//! Game session state machine driven purely by window events.
//!
//! Policy (zero FPS impact): while any game window exists nothing here
//! requests network work. When the *last* window of a game closes we emit
//! `GameExited` and record a pending trends sync, which consumers run only
//! after the game is gone.

use crate::category::{self, Category};
use crate::detect::GameInfo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    GameStarted { game: GameInfo, category: Category },
    GameExited { game: GameInfo, category: Category, played_secs: u64 },
    ClipSaved { id: String, path: String, duration_secs: u32 },
    ClipUpdated { id: String },
    ClipDeleted { id: String },
    ConfigUpdated,
    ExportFinished { id: String, output_path: String, size_bytes: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSync {
    pub game: String,
    pub category: Category,
    pub ended_at_unix: u64,
}

struct Active {
    game: GameInfo,
    started_unix: u64,
    windows: usize,
}

#[derive(Default)]
pub struct Session {
    /// window id -> game key
    win_game: HashMap<u64, String>,
    active: HashMap<String, Active>,
    pub pending_sync: Option<PendingSync>,
}

impl Session {
    pub fn in_game(&self) -> bool {
        !self.active.is_empty()
    }

    /// Most recently started active game (for status display / clip tagging).
    pub fn current_game(&self) -> Option<&GameInfo> {
        self.active.values().max_by_key(|a| a.started_unix).map(|a| &a.game)
    }

    /// A window appeared or changed. `detected` is the detector result.
    pub fn window_update(&mut self, id: u64, detected: Option<GameInfo>, now: u64) -> Vec<Event> {
        let mut out = Vec::new();
        let prev = self.win_game.get(&id).cloned();
        match (prev, detected) {
            (None, Some(g)) => out.extend(self.attach(id, g, now)),
            (Some(old_key), Some(g)) if old_key != g.key => {
                out.extend(self.detach(id, now));
                out.extend(self.attach(id, g, now));
            }
            (Some(_), None) => out.extend(self.detach(id, now)),
            (Some(_), Some(g)) => self.refresh(g), // same game, e.g. title arrived late
            _ => {}
        }
        out
    }

    pub fn window_closed(&mut self, id: u64, now: u64) -> Vec<Event> {
        self.detach(id, now)
    }

    /// Same game key reported again: adopt a better name (late window title)
    /// and re-infer the category so the post-game sync targets the right one.
    fn refresh(&mut self, game: GameInfo) {
        let Some(a) = self.active.get_mut(&game.key) else { return };
        if a.game.name == game.name {
            return;
        }
        let old_name = std::mem::replace(&mut a.game, game).name;
        let new = &a.game;
        if let Some(p) = self.pending_sync.as_mut() {
            if p.game == old_name {
                p.game = new.name.clone();
                p.category = category::infer(&new.name, &[]);
            }
        }
    }

    fn attach(&mut self, id: u64, game: GameInfo, now: u64) -> Vec<Event> {
        self.win_game.insert(id, game.key.clone());
        if let Some(a) = self.active.get_mut(&game.key) {
            a.windows += 1;
            return Vec::new();
        }
        let cat = category::infer(&game.name, &[]);
        self.active.insert(
            game.key.clone(),
            Active { game: game.clone(), started_unix: now, windows: 1 },
        );
        // Queue now (so a crash/kill still syncs later) but never fetch now.
        self.pending_sync = Some(PendingSync { game: game.name.clone(), category: cat, ended_at_unix: 0 });
        vec![Event::GameStarted { game, category: cat }]
    }

    fn detach(&mut self, id: u64, now: u64) -> Vec<Event> {
        let Some(key) = self.win_game.remove(&id) else { return Vec::new() };
        let Some(a) = self.active.get_mut(&key) else { return Vec::new() };
        a.windows = a.windows.saturating_sub(1);
        if a.windows > 0 {
            return Vec::new();
        }
        let a = self.active.remove(&key).expect("present");
        let cat = category::infer(&a.game.name, &[]);
        self.pending_sync = Some(PendingSync {
            game: a.game.name.clone(),
            category: cat,
            ended_at_unix: now,
        });
        vec![Event::GameExited {
            played_secs: now.saturating_sub(a.started_unix),
            game: a.game,
            category: cat,
        }]
    }

    /// Consumer finished the trends refresh; only valid when no game runs.
    pub fn ack_sync(&mut self) -> bool {
        if self.in_game() {
            return false;
        }
        self.pending_sync = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(key: &str, name: &str) -> GameInfo {
        GameInfo { key: key.into(), name: name.into(), steam_app_id: None, source: "t".into() }
    }

    #[test]
    fn start_and_exit_emit_events_and_queue_sync() {
        let mut s = Session::default();
        let ev = s.window_update(1, Some(g("730", "Counter-Strike 2")), 100);
        assert!(matches!(ev[0], Event::GameStarted { category: Category::TacticalFps, .. }));
        assert!(s.in_game());

        let ev = s.window_closed(1, 400);
        match &ev[0] {
            Event::GameExited { played_secs, category, .. } => {
                assert_eq!(*played_secs, 300);
                assert_eq!(*category, Category::TacticalFps);
            }
            e => panic!("unexpected {e:?}"),
        }
        assert!(!s.in_game());
        assert_eq!(s.pending_sync.as_ref().unwrap().ended_at_unix, 400);
    }

    #[test]
    fn ack_refused_while_in_game() {
        let mut s = Session::default();
        s.window_update(1, Some(g("a", "Elden Ring")), 1);
        assert!(!s.ack_sync());
        assert!(s.pending_sync.is_some());
        s.window_closed(1, 5);
        assert!(s.ack_sync());
        assert!(s.pending_sync.is_none());
    }

    #[test]
    fn multiple_windows_one_session() {
        let mut s = Session::default();
        s.window_update(1, Some(g("a", "Dota 2")), 1);
        assert!(s.window_update(2, Some(g("a", "Dota 2")), 2).is_empty());
        assert!(s.window_closed(1, 3).is_empty());
        assert_eq!(s.window_closed(2, 9).len(), 1);
    }

    #[test]
    fn window_no_longer_a_game_ends_session() {
        let mut s = Session::default();
        s.window_update(1, Some(g("a", "Dota 2")), 1);
        let ev = s.window_update(1, None, 7);
        assert!(matches!(ev[0], Event::GameExited { played_secs: 6, .. }));
    }

    #[test]
    fn late_title_fixes_name_and_category() {
        let mut s = Session::default();
        // steam window opens before its title is known
        s.window_update(1, Some(g("730", "Steam App 730")), 10);
        assert_eq!(s.pending_sync.as_ref().unwrap().category, Category::OpenWorld);
        // title arrives
        assert!(s.window_update(1, Some(g("730", "Counter-Strike 2")), 11).is_empty());
        assert_eq!(s.pending_sync.as_ref().unwrap().game, "Counter-Strike 2");
        let ev = s.window_closed(1, 20);
        match &ev[0] {
            Event::GameExited { game, category, .. } => {
                assert_eq!(game.name, "Counter-Strike 2");
                assert_eq!(*category, Category::TacticalFps);
            }
            e => panic!("unexpected {e:?}"),
        }
        assert_eq!(s.pending_sync.as_ref().unwrap().category, Category::TacticalFps);
    }

    #[test]
    fn unrelated_close_is_noop() {
        let mut s = Session::default();
        assert!(s.window_closed(42, 1).is_empty());
    }
}
