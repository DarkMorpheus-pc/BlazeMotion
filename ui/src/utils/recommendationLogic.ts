import type {
  DetectedPlayedGame,
  GameClip,
  PostGameSyncState,
  RecommendationCategoryId,
} from '../types/clip';

export interface CategoryCatalogEntry {
  id: RecommendationCategoryId;
  label: string;
  shortTag: string;
  steamTagIds: number[];
  flagshipAppIds: number[];
  description: string;
}

export const RECOMMENDATION_CATEGORIES: Record<
  RecommendationCategoryId,
  CategoryCatalogEntry
> = {
  'open-world': {
    id: 'open-world',
    label: 'Açık dünya ve serbest keşif',
    shortTag: 'Açık dünya',
    // 1695: Open World, 1644: Driving, 599: Simulation
    steamTagIds: [1695, 1644],
    // 1551360: Forza Horizon 5, 2537590: Microsoft Flight Simulator 2024, 4508340: NTE: Neverness to Everness, 3240220: GTA V Enhanced
    flagshipAppIds: [1551360, 2537590, 4508340, 3240220],
    description:
      'Geniş harita keşfi, araç/uçuş dinamikleri ve yaşayan açık dünya aksiyonu',
  },
  'tactical-fps': {
    id: 'tactical-fps',
    label: 'Taktiksel nişancı ve rekabetçi FPS',
    shortTag: 'Rekabetçi FPS',
    // 1663: FPS, 1774: Shooter
    steamTagIds: [1663, 1774],
    // 2073850: THE FINALS, 359550: Rainbow Six Siege, 2507950: Delta Force, 1172470: Apex Legends
    flagshipAppIds: [2073850, 359550, 2507950, 1172470],
    description:
      'Yüksek kare hızlı nişan alma, takım koordinasyonu ve raund tabanlı çatışma',
  },
  'souls-arpg': {
    id: 'souls-arpg',
    label: 'Aksiyon RYO ve karanlık fantezi',
    shortTag: 'Aksiyon RYO',
    // 4231: Action RPG, 29482: Souls-like
    steamTagIds: [4231, 29482],
    // 2358720: Black Myth: Wukong, 1627720: Lies of P, 814380: Sekiro, 374320: DARK SOULS III
    flagshipAppIds: [2358720, 1627720, 814380, 374320],
    description:
      'Hassas savuşturma zamanlaması, boss karşılaşmaları ve derin karakter gelişimi',
  },
  'sim-racing': {
    id: 'sim-racing',
    label: 'Pist yarışı ve sürüş simülasyonu',
    shortTag: 'Sim yarış',
    // 699: Racing, 599: Simulation
    steamTagIds: [699, 599],
    // 3058630: Assetto Corsa EVO, 284160: BeamNG.drive, 2373450: Le Mans Ultimate, 1066890: Automobilista 2
    flagshipAppIds: [3058630, 284160, 2373450, 1066890],
    description:
      'Gerçekçi lastik fiziği, telemetri odaklı pist turları ve kokpit simülasyonu',
  },
  'strategy-moba': {
    id: 'strategy-moba',
    label: 'Takım stratejisi ve MOBA',
    shortTag: 'MOBA ve strateji',
    // 9: Strategy, 3859: Multiplayer
    steamTagIds: [9, 3859],
    // 1466860: Age of Empires IV, 1142710: Total War: WARHAMMER III, 289070: Civilization VI, 386360: SMITE
    flagshipAppIds: [1466860, 1142710, 289070, 386360],
    description:
      'Harita kontrolü, eşzamanlı takım savaşları ve stratejik kaynak yönetimi',
  },
};

export function isValidRecommendationCategory(
  value: unknown
): value is RecommendationCategoryId {
  return (
    typeof value === 'string' &&
    Object.prototype.hasOwnProperty.call(RECOMMENDATION_CATEGORIES, value)
  );
}

/**
 * Infers the best recommendation category from a detected game's title, process binary, or genres.
 */
export function inferCategoryForGame(
  gameName: string,
  genres: string[] = []
): CategoryCatalogEntry {
  const norm = gameName.trim().toLowerCase();
  const genreBlob = genres.join(' ').toLowerCase();

  // Open-world flagship matches (Forza Horizon series, GTA, Flight Sim, NTE, Cyberpunk, Rust, etc.)
  if (
    norm.includes('forza horizon') ||
    norm.includes('grand theft auto') ||
    norm.includes('gta') ||
    norm.includes('flight simulator') ||
    norm.includes('neverness') ||
    norm.includes('cyberpunk') ||
    norm.includes('red dead') ||
    norm.includes('euro truck') ||
    norm.includes('crimson desert')
  ) {
    return RECOMMENDATION_CATEGORIES['open-world'];
  }

  // Dedicated circuit sim-racing matches
  if (
    norm.includes('assetto corsa') ||
    norm.includes('iracing') ||
    norm.includes('automobilista') ||
    norm.includes('le mans') ||
    norm.includes('f1 ') ||
    norm.includes('beamng')
  ) {
    return RECOMMENDATION_CATEGORIES['sim-racing'];
  }

  // Souls-like / Action RPG matches
  if (
    norm.includes('elden ring') ||
    norm.includes('dark souls') ||
    norm.includes('sekiro') ||
    norm.includes('wukong') ||
    norm.includes('lies of p') ||
    norm.includes('witcher') ||
    norm.includes('baldur')
  ) {
    return RECOMMENDATION_CATEGORIES['souls-arpg'];
  }

  // MOBA / Strategy matches
  if (
    norm.includes('dota') ||
    norm.includes('league of legends') ||
    norm.includes('age of empires') ||
    norm.includes('civilization') ||
    norm.includes('total war')
  ) {
    return RECOMMENDATION_CATEGORIES['strategy-moba'];
  }

  // Tactical FPS / Shooter matches
  if (
    norm.includes('counter-strike') ||
    norm.includes('cs2') ||
    norm.includes('apex') ||
    norm.includes('valorant') ||
    norm.includes('overwatch') ||
    norm.includes('rainbow six') ||
    norm.includes('finals') ||
    norm.includes('pubg')
  ) {
    return RECOMMENDATION_CATEGORIES['tactical-fps'];
  }

  // Fallback to genre keywords when an arbitrary Steam game is watched
  if (genreBlob.includes('yarış')) {
    return RECOMMENDATION_CATEGORIES['open-world'];
  }
  if (genreBlob.includes('ryo') || genreBlob.includes('rol yapma')) {
    return RECOMMENDATION_CATEGORIES['souls-arpg'];
  }
  if (genreBlob.includes('strateji')) {
    return RECOMMENDATION_CATEGORIES['strategy-moba'];
  }
  if (genreBlob.includes('simülasyon') || genreBlob.includes('macera')) {
    return RECOMMENDATION_CATEGORIES['open-world'];
  }

  return RECOMMENDATION_CATEGORIES['open-world'];
}

/**
 * Automatically detects played games from local clips and active/recent sessions,
 * ordering by most recently played first.
 */
export function detectPlayedGamesFromClips(
  clips: GameClip[],
  prioritizedGame?: string
): DetectedPlayedGame[] {
  const map = new Map<
    string,
    {
      game: string;
      processName: string;
      clipCount: number;
      lastPlayedIso: string;
    }
  >();

  for (const clip of clips) {
    const existing = map.get(clip.game);
    if (!existing) {
      map.set(clip.game, {
        game: clip.game,
        processName: clip.processName,
        clipCount: 1,
        lastPlayedIso: clip.createdAtIso,
      });
    } else {
      existing.clipCount += 1;
      if (clip.createdAtIso > existing.lastPlayedIso) {
        existing.lastPlayedIso = clip.createdAtIso;
      }
    }
  }

  if (prioritizedGame && !map.has(prioritizedGame)) {
    map.set(prioritizedGame, {
      game: prioritizedGame,
      processName: `${prioritizedGame
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '_')}.exe`,
      clipCount: 0,
      lastPlayedIso: new Date().toISOString(),
    });
  }

  const list: DetectedPlayedGame[] = Array.from(map.values()).map((entry) => {
    const cat = inferCategoryForGame(entry.game);
    return {
      game: entry.game,
      processName: entry.processName,
      clipCount: entry.clipCount,
      categoryId: cat.id,
      categoryLabel: cat.shortTag,
      lastPlayedIso: entry.lastPlayedIso,
    };
  });

  return list.sort((a, b) => {
    if (prioritizedGame) {
      if (a.game === prioritizedGame && b.game !== prioritizedGame) return -1;
      if (b.game === prioritizedGame && a.game !== prioritizedGame) return 1;
    }
    return b.lastPlayedIso.localeCompare(a.lastPlayedIso);
  });
}

export type PostGameSyncEvent =
  | { type: 'ENTER_GAME'; game: string }
  | { type: 'ACTIVITY_IN_GAME'; game: string }
  | { type: 'EXIT_GAME'; timestampLabel: string }
  | { type: 'SELECT_DETECTED_GAME_IDLE'; game: string; timestampLabel: string };

export interface PostGameSyncTransitionResult {
  nextState: PostGameSyncState;
  shouldTriggerNetworkSync: boolean;
  syncTargetGame: string | null;
  syncTargetCategory: RecommendationCategoryId | null;
}

/**
 * Enforces Blaze Motion's zero-FPS-drop deferred sync policy:
 * - While `isInGame` is true, NO background recommendation network sync is ever triggered;
 *   any played/recorded game is queued into `pendingSyncGame`.
 * - Immediately when `EXIT_GAME` fires, the queued game's category sync runs automatically.
 */
export function evaluatePostGameSyncTransition(
  state: PostGameSyncState,
  event: PostGameSyncEvent
): PostGameSyncTransitionResult {
  if (event.type === 'ENTER_GAME') {
    return {
      nextState: {
        ...state,
        isInGame: true,
        activeGame: event.game,
        pendingSyncGame: event.game,
      },
      shouldTriggerNetworkSync: false,
      syncTargetGame: null,
      syncTargetCategory: null,
    };
  }

  if (event.type === 'ACTIVITY_IN_GAME') {
    if (state.isInGame) {
      return {
        nextState: {
          ...state,
          activeGame: event.game,
          pendingSyncGame: event.game,
        },
        shouldTriggerNetworkSync: false,
        syncTargetGame: null,
        syncTargetCategory: null,
      };
    }

    const cat = inferCategoryForGame(event.game);
    return {
      nextState: {
        ...state,
        activeGame: event.game,
        lastSyncedGame: event.game,
        lastSyncedCategory: cat.id,
      },
      shouldTriggerNetworkSync: true,
      syncTargetGame: event.game,
      syncTargetCategory: cat.id,
    };
  }

  if (event.type === 'EXIT_GAME') {
    const targetGame = state.pendingSyncGame || state.activeGame;
    const cat = inferCategoryForGame(targetGame);
    return {
      nextState: {
        isInGame: false,
        activeGame: targetGame,
        pendingSyncGame: null,
        lastSyncedGame: targetGame,
        lastSyncedCategory: cat.id,
        lastSyncedAtLabel: event.timestampLabel,
      },
      shouldTriggerNetworkSync: true,
      syncTargetGame: targetGame,
      syncTargetCategory: cat.id,
    };
  }

  // SELECT_DETECTED_GAME_IDLE
  if (state.isInGame) {
    return {
      nextState: {
        ...state,
        activeGame: event.game,
        pendingSyncGame: event.game,
      },
      shouldTriggerNetworkSync: false,
      syncTargetGame: null,
      syncTargetCategory: null,
    };
  }

  const cat = inferCategoryForGame(event.game);
  return {
    nextState: {
      ...state,
      lastSyncedGame: event.game,
      lastSyncedCategory: cat.id,
      lastSyncedAtLabel: event.timestampLabel,
    },
    shouldTriggerNetworkSync: true,
    syncTargetGame: event.game,
    syncTargetCategory: cat.id,
  };
}
