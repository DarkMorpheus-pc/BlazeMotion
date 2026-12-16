//! Game category inference (port of the prototype's `inferCategoryForGame`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    OpenWorld,
    TacticalFps,
    SoulsArpg,
    SimRacing,
    StrategyMoba,
}

impl Category {
    pub fn id(self) -> &'static str {
        match self {
            Category::OpenWorld => "open-world",
            Category::TacticalFps => "tactical-fps",
            Category::SoulsArpg => "souls-arpg",
            Category::SimRacing => "sim-racing",
            Category::StrategyMoba => "strategy-moba",
        }
    }

    /// Steam store tag ids used by the trends view for this category.
    pub fn steam_tag_ids(self) -> &'static [u32] {
        match self {
            Category::OpenWorld => &[1695, 1644],
            Category::TacticalFps => &[1663, 1774],
            Category::SoulsArpg => &[4231, 29482],
            Category::SimRacing => &[699, 599],
            Category::StrategyMoba => &[9, 3859],
        }
    }
}

const OPEN_WORLD: &[&str] = &[
    "forza horizon", "grand theft auto", "gta", "flight simulator", "neverness",
    "cyberpunk", "red dead", "euro truck", "crimson desert",
];
const SIM_RACING: &[&str] = &[
    "assetto corsa", "iracing", "automobilista", "le mans", "f1 ", "beamng",
];
const SOULS: &[&str] = &[
    "elden ring", "dark souls", "sekiro", "wukong", "lies of p", "witcher", "baldur",
];
const MOBA: &[&str] = &[
    "dota", "league of legends", "age of empires", "civilization", "total war",
];
const FPS: &[&str] = &[
    "counter-strike", "cs2", "apex", "valorant", "overwatch", "rainbow six",
    "finals", "pubg",
];

fn any(hay: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| hay.contains(n))
}

/// Infer a category from the game title and (optional) store genres.
/// Order matters and mirrors the prototype so behaviour stays identical.
pub fn infer(game_name: &str, genres: &[String]) -> Category {
    let norm = game_name.trim().to_lowercase();
    let genre_blob = genres.join(" ").to_lowercase();

    if any(&norm, OPEN_WORLD) {
        return Category::OpenWorld;
    }
    if any(&norm, SIM_RACING) {
        return Category::SimRacing;
    }
    if any(&norm, SOULS) {
        return Category::SoulsArpg;
    }
    if any(&norm, MOBA) {
        return Category::StrategyMoba;
    }
    if any(&norm, FPS) {
        return Category::TacticalFps;
    }
    if genre_blob.contains("yarış") && !genre_blob.contains("simülasyon") {
        return Category::SimRacing;
    }
    if genre_blob.contains("racing") {
        return Category::SimRacing;
    }
    if genre_blob.contains("ryo") || genre_blob.contains("rol yapma") || genre_blob.contains("rpg") {
        return Category::SoulsArpg;
    }
    if genre_blob.contains("strateji") || genre_blob.contains("strategy") {
        return Category::StrategyMoba;
    }
    if genre_blob.contains("shooter") || genre_blob.contains("nişancı") || genre_blob.contains("fps") {
        return Category::TacticalFps;
    }
    Category::OpenWorld
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_titles() {
        assert_eq!(infer("Forza Horizon 4", &[]), Category::OpenWorld);
        assert_eq!(infer("Counter-Strike 2", &[]), Category::TacticalFps);
        assert_eq!(infer("ELDEN RING", &[]), Category::SoulsArpg);
        assert_eq!(infer("Assetto Corsa Competizione", &[]), Category::SimRacing);
        assert_eq!(infer("Dota 2", &[]), Category::StrategyMoba);
    }

    #[test]
    fn genre_fallback_and_default() {
        assert_eq!(infer("Unknown Game", &["Strategy".into()]), Category::StrategyMoba);
        assert_eq!(infer("Unknown Game", &["Racing".into()]), Category::SimRacing);
        assert_eq!(infer("Unknown Game", &[]), Category::OpenWorld);
    }

    #[test]
    fn ids_are_kebab_case_serde() {
        let s = serde_json::to_string(&Category::SoulsArpg).unwrap();
        assert_eq!(s, "\"souls-arpg\"");
        assert_eq!(Category::SoulsArpg.id(), "souls-arpg");
    }
}
