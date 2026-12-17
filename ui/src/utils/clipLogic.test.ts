import test from 'node:test';
import assert from 'node:assert/strict';
import {
  calculateReplayBufferRamMB,
  calculateRingBufferTimelineGeometry,
  calculateTargetExportBitrateKbps,
  clampBufferDurationSec,
  detectHotkeyConflict,
  filterAndSortClips,
  formatBufferDurationLabel,
  formatTimecode,
  groupClipsByDaySection,
  validateTrimRange,
} from './clipLogic';
import {
  buildSuggestedProcessBinary,
  decodeSteamPlainText,
  extractDominantAmbientPairFromRgba,
  formatSteamPriceLabel,
  isAllowedSteamUrl,
} from './steamLogic';
import {
  detectPlayedGamesFromClips,
  evaluatePostGameSyncTransition,
  inferCategoryForGame,
} from './recommendationLogic';
import { GameClip, HotkeyBinding, PostGameSyncState } from '../types/clip';

test('clampBufferDurationSec and formatBufferDurationLabel handle 30s, 1m, 90s, and bounds', () => {
  assert.equal(clampBufferDurationSec(3), 10);
  assert.equal(clampBufferDurationSec(900), 600);
  assert.equal(formatBufferDurationLabel(30), '30 sn');
  assert.equal(formatBufferDurationLabel(60), '1 dk');
  assert.equal(formatBufferDurationLabel(60, true), '1dk');
  assert.equal(formatBufferDurationLabel(90), '1 dk 30 sn');
});

test('calculateRingBufferTimelineGeometry keeps primary, extended, and tail within 0..100%', () => {
  const geo = calculateRingBufferTimelineGeometry(60, 120, 3);
  assert.ok(geo.extendedStartPct >= 0);
  assert.ok(geo.primaryStartPct > geo.extendedStartPct);
  assert.ok(geo.triggerPct > geo.primaryStartPct);
  assert.ok(Math.abs(geo.triggerPct + geo.tailWidthPct - 100) < 0.2);
});

test('calculateReplayBufferRamMB computes circular RAM usage accurately', () => {
  const ram60 = calculateReplayBufferRamMB(24, 60, 3);
  assert.equal(ram60, 195.4);

  const ram120 = calculateReplayBufferRamMB(24, 120, 3);
  assert.ok(ram120 > ram60 * 1.9);
});

test('calculateTargetExportBitrateKbps fits trimmed clip under Discord 10 MB limit', () => {
  const res = calculateTargetExportBitrateKbps(10, 30, 160);
  assert.ok(res.estimatedFinalMB <= 10, `Expected <= 10MB, got ${res.estimatedFinalMB}`);
  assert.ok(res.videoBitrateKbps > 2000);
  assert.equal(res.qualityTier, 'Dengeli');
});

test('validateTrimRange enforces bounds and minimum clip length', () => {
  const valid = validateTrimRange(5, 25, 45, 2);
  assert.equal(valid.trimStartSec, 5);
  assert.equal(valid.trimEndSec, 25);
  assert.equal(valid.trimmedDurationSec, 20);

  const inverted = validateTrimRange(44.5, 44.6, 45, 3);
  assert.equal(inverted.trimStartSec, 42);
  assert.equal(inverted.trimEndSec, 45);
  assert.equal(inverted.trimmedDurationSec, 3);
});

test('formatTimecode produces zero-padded tabular strings', () => {
  assert.equal(formatTimecode(0), '00:00');
  assert.equal(formatTimecode(65.4, false), '01:05');
  assert.equal(formatTimecode(65.4, true), '01:05.4');
});

test('filterAndSortClips filters by game, status, query, and sorts properly', () => {
  const sampleClips: GameClip[] = [
    {
      id: 'c1',
      title: 'Mirage A bölgesi 1v4 clutch',
      game: 'Counter-Strike 2',
      processName: 'cs2',
      thumbnailUrl: '/a.jpg',
      durationSec: 45,
      trimStartSec: 0,
      trimEndSec: 45,
      resolution: '2560x1440',
      fps: 120,
      encoder: 'VA-API HEVC',
      sizeMB: 98.4,
      createdAtIso: '2026-12-15T19:00:00Z',
      relativeTimeLabel: '14 dk önce',
      origin: 'hotkey',
      favorite: true,
      isEdited: false,
      folder: 'Sezon 4 clutch',
      playbackSpeed: 1,
      aspectMode: '16:9',
      overlayCaption: '',
      bookmarks: [{ id: 'b1', timeSec: 18, label: 'AWP Flick', kind: 'clutch' }],
      audioTracks: [],
      localFilePath: '~/Videolar/BlazeMotion/cs2_1.mp4',
    },
    {
      id: 'c2',
      title: 'Maliketh 2. aşama hasarsız savuşturma',
      game: 'Elden Ring',
      processName: 'eldenring.exe',
      thumbnailUrl: '/b.jpg',
      durationSec: 60,
      trimStartSec: 5,
      trimEndSec: 55,
      resolution: '1920x1080',
      fps: 60,
      encoder: 'VA-API AV1',
      sizeMB: 64.2,
      createdAtIso: '2026-12-15T20:00:00Z',
      relativeTimeLabel: '5 dk önce',
      origin: 'auto',
      favorite: false,
      isEdited: true,
      folder: 'Boss denemeleri',
      playbackSpeed: 1,
      aspectMode: '16:9',
      overlayCaption: 'No Hit',
      bookmarks: [],
      audioTracks: [],
      localFilePath: '~/Videolar/BlazeMotion/er_1.mp4',
    },
  ];

  const byBookmark = filterAndSortClips(sampleClips, {
    query: 'awp',
    game: 'Tümü',
    status: 'all',
    folder: 'Tümü',
    sortBy: 'newest',
  });
  assert.equal(byBookmark.length, 1);
  assert.equal(byBookmark[0].id, 'c1');

  const onlyAuto = filterAndSortClips(sampleClips, {
    query: '',
    game: 'Tümü',
    status: 'auto',
    folder: 'Tümü',
    sortBy: 'newest',
  });
  assert.equal(onlyAuto.length, 1);
  assert.equal(onlyAuto[0].id, 'c2');

  const sortedBySize = filterAndSortClips(sampleClips, {
    query: '',
    game: 'Tümü',
    status: 'all',
    folder: 'Tümü',
    sortBy: 'size',
  });
  assert.equal(sortedBySize[0].id, 'c1');
});

test('detectHotkeyConflict finds colliding shortcuts on other actions', () => {
  const bindings: HotkeyBinding[] = [
    { id: 'save-clip', label: 'Klip kaydet', description: '', combo: 'F8' },
    { id: 'add-bookmark', label: 'Yer imi', description: '', combo: 'F10' },
  ];

  assert.equal(detectHotkeyConflict(bindings, 'add-bookmark', 'f8')?.id, 'save-clip');
  assert.equal(detectHotkeyConflict(bindings, 'save-clip', 'F8'), null);
  assert.equal(detectHotkeyConflict(bindings, 'add-bookmark', 'Ctrl+F10'), null);
});

test('isAllowedSteamUrl permits official HTTPS Steam hosts and rejects unsafe URLs', () => {
  assert.equal(
    isAllowedSteamUrl(
      'https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/730/header.jpg'
    ),
    true
  );
  assert.equal(
    isAllowedSteamUrl('https://store.steampowered.com/app/730/'),
    true
  );
  assert.equal(
    isAllowedSteamUrl('http://store.steampowered.com/app/730/'),
    false
  );
  assert.equal(isAllowedSteamUrl('javascript:alert(1)'), false);
  assert.equal(isAllowedSteamUrl('https://evil.example.com/header.jpg'), false);
});

test('decodeSteamPlainText and formatSteamPriceLabel sanitize entities and format currencies', () => {
  assert.equal(
    decodeSteamPlainText('<b>Fast &amp; Tactical</b> &quot;RPG&quot;   action'),
    'Fast & Tactical "RPG" action'
  );
  assert.equal(formatSteamPriceLabel(0, 'USD'), 'Ücretsiz');
  assert.equal(formatSteamPriceLabel(1499, 'USD'), '$14.99');
  assert.equal(formatSteamPriceLabel(undefined, 'USD'), 'Mağazada gör');
});

test('extractDominantAmbientPairFromRgba extracts and harmonizes artwork colors', () => {
  // 4 pixels: first 2 warm coral-pink, last 2 cool deep blue
  const sample = [
    220, 95, 130, 255,
    210, 100, 125, 255,
    60, 110, 190, 255,
    65, 115, 185, 255,
  ];
  const pair = extractDominantAmbientPairFromRgba(sample, 100, 'Test');
  assert.ok(pair.primary.r > pair.primary.b);
  assert.ok(pair.secondary.b > pair.secondary.r);

  assert.equal(
    buildSuggestedProcessBinary('Counter-Strike 2', true),
    'counter_strike_2.x86_64'
  );
  assert.equal(
    buildSuggestedProcessBinary("Toku's 12 Adventures", false),
    'toku_s_12_adventures.exe'
  );
});

test('groupClipsByDaySection buckets clips into Bugün, Dün, and formatted Turkish dates', () => {
  const stub = (id: string, iso: string, game: string): GameClip => ({
    id,
    title: id,
    game,
    processName: 'cs2',
    thumbnailUrl: '/a.jpg',
    durationSec: 30,
    trimStartSec: 0,
    trimEndSec: 30,
    resolution: '1920x1080',
    fps: 60,
    encoder: 'VA-API HEVC',
    sizeMB: 25,
    createdAtIso: iso,
    relativeTimeLabel: 'Az önce',
    origin: 'hotkey',
    favorite: false,
    isEdited: false,
    folder: 'Genel',
    playbackSpeed: 1,
    aspectMode: '16:9',
    overlayCaption: '',
    bookmarks: [],
    audioTracks: [],
    localFilePath: '/tmp/a.mp4',
  });

  const groups = groupClipsByDaySection(
    [
      stub('1', '2026-12-16T10:00:00Z', 'Counter-Strike 2'),
      stub('2', '2026-12-15T18:00:00Z', 'Elden Ring'),
      stub('3', '2026-11-29T12:00:00Z', 'Dota 2'),
    ],
    '2026-12-16T15:00:00Z'
  );

  assert.equal(groups.length, 3);
  assert.equal(groups[0].dayLabel, 'Bugün');
  assert.equal(groups[1].dayLabel, 'Dün');
  assert.equal(groups[2].dayLabel, '29 Kasım 2026');
});

test('inferCategoryForGame maps Forza Horizon 4 to open-world with FH5, MSFS, NTE, and GTA flagships', () => {
  const fh4Cat = inferCategoryForGame('Forza Horizon 4');
  assert.equal(fh4Cat.id, 'open-world');
  // 1551360: FH5, 2537590: MSFS 2024, 4508340: NTE, 3240220: GTA V Enhanced
  assert.deepEqual(fh4Cat.flagshipAppIds, [1551360, 2537590, 4508340, 3240220]);

  assert.equal(inferCategoryForGame('Counter-Strike 2').id, 'tactical-fps');
  assert.equal(inferCategoryForGame('Elden Ring').id, 'souls-arpg');
  assert.equal(inferCategoryForGame('Assetto Corsa Competizione').id, 'sim-racing');
  assert.equal(inferCategoryForGame('Dota 2').id, 'strategy-moba');
});

test('evaluatePostGameSyncTransition defers network sync while in-game and triggers immediately on exit', () => {
  const initial: PostGameSyncState = {
    isInGame: false,
    activeGame: 'Forza Horizon 4',
    pendingSyncGame: null,
    lastSyncedGame: 'Forza Horizon 4',
    lastSyncedCategory: 'open-world',
    lastSyncedAtLabel: 'Başlangıç',
  };

  // 1. Enter Elden Ring session -> must NOT trigger network sync
  const entered = evaluatePostGameSyncTransition(initial, {
    type: 'ENTER_GAME',
    game: 'Elden Ring',
  });
  assert.equal(entered.shouldTriggerNetworkSync, false);
  assert.equal(entered.nextState.isInGame, true);
  assert.equal(entered.nextState.pendingSyncGame, 'Elden Ring');
  // Last synced remains Forza Horizon 4 while Elden Ring is still running!
  assert.equal(entered.nextState.lastSyncedGame, 'Forza Horizon 4');

  // 2. Record clip during Elden Ring -> still deferred (0 FPS impact)
  const midGame = evaluatePostGameSyncTransition(entered.nextState, {
    type: 'ACTIVITY_IN_GAME',
    game: 'Elden Ring',
  });
  assert.equal(midGame.shouldTriggerNetworkSync, false);

  // 3. Exit Elden Ring -> immediately triggers post-game network sync for souls-arpg
  const exited = evaluatePostGameSyncTransition(midGame.nextState, {
    type: 'EXIT_GAME',
    timestampLabel: 'Az önce',
  });
  assert.equal(exited.shouldTriggerNetworkSync, true);
  assert.equal(exited.syncTargetGame, 'Elden Ring');
  assert.equal(exited.syncTargetCategory, 'souls-arpg');
  assert.equal(exited.nextState.isInGame, false);
  assert.equal(exited.nextState.lastSyncedGame, 'Elden Ring');
});

test('detectPlayedGamesFromClips extracts unique games, clip counts, and categories sorted by recency', () => {
  const mk = (id: string, game: string, iso: string): GameClip => ({
    id,
    title: id,
    game,
    processName: 'proc',
    thumbnailUrl: '/a.jpg',
    durationSec: 30,
    trimStartSec: 0,
    trimEndSec: 30,
    resolution: '1920x1080',
    fps: 60,
    encoder: 'VA-API HEVC',
    sizeMB: 20,
    createdAtIso: iso,
    relativeTimeLabel: 'Az önce',
    origin: 'hotkey',
    favorite: false,
    isEdited: false,
    folder: 'Genel',
    playbackSpeed: 1,
    aspectMode: '16:9',
    overlayCaption: '',
    bookmarks: [],
    audioTracks: [],
    localFilePath: '/tmp/a.mp4',
  });

  const detected = detectPlayedGamesFromClips([
    mk('1', 'Counter-Strike 2', '2026-12-14T10:00:00Z'),
    mk('2', 'Forza Horizon 4', '2026-12-15T20:00:00Z'),
    mk('3', 'Forza Horizon 4', '2026-12-15T21:00:00Z'),
  ]);

  assert.equal(detected.length, 2);
  assert.equal(detected[0].game, 'Forza Horizon 4');
  assert.equal(detected[0].clipCount, 2);
  assert.equal(detected[0].categoryId, 'open-world');
});


