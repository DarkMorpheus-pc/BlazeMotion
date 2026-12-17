import {
  GameClip,
  HotkeyBinding,
  LibraryFilterState,
  RecorderSettings,
} from '../types/clip';

/**
 * Clamps user-configured retroactive buffer duration between 10s and 600s (10 min).
 */
export function clampBufferDurationSec(seconds: number): number {
  if (!Number.isFinite(seconds)) return 30;
  return Math.max(10, Math.min(600, Math.round(seconds)));
}

/**
 * Formats retroactive buffer seconds into concise Turkish human labels
 * (e.g. 30 -> "30 sn", 60 -> "1 dk", 90 -> "1 dk 30 sn", 120 -> "2 dk").
 */
export function formatBufferDurationLabel(
  seconds: number,
  compact = false
): string {
  const safe = clampBufferDurationSec(seconds);
  const mins = Math.floor(safe / 60);
  const remSec = safe % 60;

  if (mins === 0) {
    return compact ? `${safe}sn` : `${safe} sn`;
  }
  if (remSec === 0) {
    return compact ? `${mins}dk` : `${mins} dk`;
  }
  return compact ? `${mins}dk ${remSec}sn` : `${mins} dk ${remSec} sn`;
}

/**
 * Computes normalized percentage coordinates for the retroactive ring-buffer timeline ruler.
 */
export function calculateRingBufferTimelineGeometry(
  primarySec: number,
  extendedSec: number,
  postTailSec: number
): {
  horizonPastSec: number;
  totalAxisSec: number;
  extendedStartPct: number;
  primaryStartPct: number;
  triggerPct: number;
  tailWidthPct: number;
} {
  const safePrimary = clampBufferDurationSec(primarySec);
  const safeExtended = Math.max(safePrimary, clampBufferDurationSec(extendedSec));
  const safeTail = Math.max(0, Math.min(30, Math.round(postTailSec)));

  // Keep a readable past horizon at least 20% wider than the largest active window (capped to 600s)
  const horizonPastSec = Math.max(
    safeExtended,
    safeExtended <= 60 ? 90 : safeExtended <= 180 ? 240 : Math.min(600, Math.ceil((safeExtended * 1.15) / 30) * 30)
  );
  const totalAxisSec = horizonPastSec + safeTail;

  const triggerPct = Math.round((horizonPastSec / totalAxisSec) * 1000) / 10;
  const extendedStartPct =
    Math.round(((horizonPastSec - safeExtended) / totalAxisSec) * 1000) / 10;
  const primaryStartPct =
    Math.round(((horizonPastSec - safePrimary) / totalAxisSec) * 1000) / 10;
  const tailWidthPct = Math.max(0, Math.round((100 - triggerPct) * 10) / 10);

  return {
    horizonPastSec,
    totalAxisSec,
    extendedStartPct,
    primaryStartPct,
    triggerPct,
    tailWidthPct,
  };
}

/**
 * Calculates circular RAM (/dev/shm) consumption in MB for the Rust ring buffer.
 * Accounts for the largest active retroactive window (max of primary or extended buffer) + post-trigger tail.
 */
export function calculateReplayBufferRamMB(
  bitrateMbps: number,
  durationSec: number,
  audioTracksCount = 3
): number {
  const safeBitrate = Math.max(1, bitrateMbps);
  const safeDuration = Math.max(5, durationSec);
  const safeTracks = Math.max(1, audioTracksCount);

  const audioMbps = safeTracks * 0.192;
  const rawMegabytes = ((safeBitrate + audioMbps) * safeDuration) / 8;
  const withOverhead = rawMegabytes * 1.06;
  return Math.round(withOverhead * 10) / 10;
}

/**
 * Generates an authentic Rust daemon TOML configuration preview (`~/.config/blaze-motion/config.toml`).
 */
export function generateRustDaemonToml(settings: RecorderSettings): string {
  const saveKey =
    settings.hotkeys.find((h) => h.id === 'save-clip')?.combo ?? 'F8';
  const longKey =
    settings.hotkeys.find((h) => h.id === 'save-long-clip')?.combo ?? 'Shift+F8';

  return `[engine]
runtime = "tokio-uring"
capture_backend = "${settings.displayBackend}"
workflow_mode = "${settings.captureMode}"

[encoder]
codec = "${settings.encoder}"
rate_control = "${settings.rateControl}"
resolution = "${settings.resolution}"
fps = ${settings.fps}
bitrate_mbps = ${settings.bitrateMbps}

[ring_buffer]
storage = "${settings.bufferStorage}"
retroactive_sec = ${settings.replayBufferSec}
extended_retroactive_sec = ${settings.extendedBufferSec}
post_trigger_tail_sec = ${settings.postTriggerTailSec}

[hotkeys]
clip_retroactive = "${saveKey}"
clip_extended = "${longKey}"`;
}

/**
 * Calculates target video bitrate (in kbps) needed to fit a trimmed clip inside
 * a file-size cap (e.g. Discord 10 MB or 25 MB limit) with a safety margin.
 */
export function calculateTargetExportBitrateKbps(
  targetSizeMB: number,
  trimmedDurationSec: number,
  audioBitrateKbps = 160
): {
  videoBitrateKbps: number;
  estimatedFinalMB: number;
  qualityTier: 'Yüksek' | 'Dengeli' | 'Sıkıştırılmış';
} {
  const safeDuration = Math.max(1, trimmedDurationSec);
  const usableMegabits = Math.max(0.5, targetSizeMB * 0.94) * 8;
  const totalBitrateKbps = Math.floor((usableMegabits * 1000) / safeDuration);
  const videoBitrateKbps = Math.max(450, totalBitrateKbps - audioBitrateKbps);
  const estimatedFinalMB =
    Math.round(
      (((videoBitrateKbps + audioBitrateKbps) * safeDuration) / 8000) * 10
    ) / 10;

  let qualityTier: 'Yüksek' | 'Dengeli' | 'Sıkıştırılmış' = 'Yüksek';
  if (videoBitrateKbps < 2200) {
    qualityTier = 'Sıkıştırılmış';
  } else if (videoBitrateKbps < 5500) {
    qualityTier = 'Dengeli';
  }

  return {
    videoBitrateKbps,
    estimatedFinalMB,
    qualityTier,
  };
}

/**
 * Clamps non-destructive Trim In and Trim Out handles so a clip always stays
 * within [0, totalDuration] and maintains at least `minClipLength` seconds.
 */
export function validateTrimRange(
  trimStart: number,
  trimEnd: number,
  totalDuration: number,
  minClipLength = 2
): { trimStartSec: number; trimEndSec: number; trimmedDurationSec: number } {
  const safeTotal = Math.max(minClipLength, totalDuration);
  const effectiveMin = Math.min(minClipLength, safeTotal);

  let clampedStart = Math.max(0, Math.min(trimStart, safeTotal - effectiveMin));
  let clampedEnd = Math.max(
    clampedStart + effectiveMin,
    Math.min(trimEnd, safeTotal)
  );

  if (clampedEnd - clampedStart < effectiveMin) {
    clampedStart = Math.max(0, clampedEnd - effectiveMin);
  }

  clampedStart = Math.round(clampedStart * 10) / 10;
  clampedEnd = Math.round(clampedEnd * 10) / 10;

  return {
    trimStartSec: clampedStart,
    trimEndSec: clampedEnd,
    trimmedDurationSec: Math.round((clampedEnd - clampedStart) * 10) / 10,
  };
}

/**
 * Formats seconds into tabular timecode `MM:SS` or `MM:SS.d`.
 */
export function formatTimecode(seconds: number, includeTenths = false): string {
  const safe = Math.max(0, Number.isFinite(seconds) ? seconds : 0);
  const mins = Math.floor(safe / 60);
  const secs = Math.floor(safe % 60);
  const tenths = Math.floor((safe - Math.floor(safe)) * 10);

  const mm = String(mins).padStart(2, '0');
  const ss = String(secs).padStart(2, '0');

  return includeTenths ? `${mm}:${ss}.${tenths}` : `${mm}:${ss}`;
}

/**
 * Filters and sorts library clips deterministically.
 */
export function filterAndSortClips(
  clips: GameClip[],
  filter: LibraryFilterState
): GameClip[] {
  const normalizedQuery = filter.query.trim().toLowerCase();

  const filtered = clips.filter((clip) => {
    if (filter.game !== 'Tümü' && clip.game !== filter.game) {
      return false;
    }
    if (filter.folder !== 'Tümü' && clip.folder !== filter.folder) {
      return false;
    }
    if (filter.status === 'favorites' && !clip.favorite) {
      return false;
    }
    if (filter.status === 'auto' && clip.origin !== 'auto') {
      return false;
    }
    if (filter.status === 'edited' && !clip.isEdited) {
      return false;
    }

    if (normalizedQuery.length > 0) {
      const inTitle = clip.title.toLowerCase().includes(normalizedQuery);
      const inGame = clip.game.toLowerCase().includes(normalizedQuery);
      const inFolder = clip.folder.toLowerCase().includes(normalizedQuery);
      const inBookmarks = clip.bookmarks.some((b) =>
        b.label.toLowerCase().includes(normalizedQuery)
      );
      if (!inTitle && !inGame && !inFolder && !inBookmarks) {
        return false;
      }
    }

    return true;
  });

  return [...filtered].sort((a, b) => {
    if (filter.sortBy === 'duration') {
      const durA = a.trimEndSec - a.trimStartSec;
      const durB = b.trimEndSec - b.trimStartSec;
      return durB - durA;
    }
    if (filter.sortBy === 'size') {
      return b.sizeMB - a.sizeMB;
    }
    return b.createdAtIso.localeCompare(a.createdAtIso);
  });
}

/**
 * Checks whether a newly pressed hotkey combination collides with an existing action.
 */
export function detectHotkeyConflict(
  bindings: HotkeyBinding[],
  targetId: HotkeyBinding['id'],
  newCombo: string
): HotkeyBinding | null {
  const normalized = newCombo.trim().toUpperCase();
  if (!normalized) return null;

  return (
    bindings.find(
      (b) => b.id !== targetId && b.combo.trim().toUpperCase() === normalized
    ) ?? null
  );
}

export interface ClipDayGroup {
  dayKey: string;
  dayLabel: string;
  gamesSummary: string;
  clips: GameClip[];
}

/**
 * Groups filtered clips into chronological day buckets (similar to Medal's Library day sections)
 * while preserving the caller's sort order inside each bucket when sorting by newest, or returning a single bucket for metric sorts.
 */
export function groupClipsByDaySection(
  clips: GameClip[],
  referenceNowIso?: string
): ClipDayGroup[] {
  if (clips.length === 0) return [];

  const refDate = referenceNowIso ? new Date(referenceNowIso) : new Date();
  const refDayStamp = Number.isNaN(refDate.getTime())
    ? ''
    : refDate.toISOString().slice(0, 10);

  const yesterdayDate = new Date(refDate.getTime() - 24 * 60 * 60 * 1000);
  const yesterdayStamp = Number.isNaN(yesterdayDate.getTime())
    ? ''
    : yesterdayDate.toISOString().slice(0, 10);

  const monthNames = [
    'Ocak',
    'Şubat',
    'Mart',
    'Nisan',
    'Mayıs',
    'Haziran',
    'Temmuz',
    'Ağustos',
    'Eylül',
    'Ekim',
    'Kasım',
    'Aralık',
  ];

  const map = new Map<string, GameClip[]>();
  for (const clip of clips) {
    const parsed = new Date(clip.createdAtIso);
    const key = Number.isNaN(parsed.getTime())
      ? 'yerel'
      : parsed.toISOString().slice(0, 10);
    const bucket = map.get(key);
    if (bucket) {
      bucket.push(clip);
    } else {
      map.set(key, [clip]);
    }
  }

  const groups: ClipDayGroup[] = [];
  for (const [dayKey, dayClips] of map.entries()) {
    let dayLabel = 'Yerel kayıtlar';
    if (dayKey === refDayStamp) {
      dayLabel = 'Bugün';
    } else if (dayKey === yesterdayStamp) {
      dayLabel = 'Dün';
    } else if (dayKey !== 'yerel') {
      const [yyyy, mm, dd] = dayKey.split('-').map((n) => Number(n));
      const monthName = monthNames[(mm || 1) - 1] ?? '';
      dayLabel = `${dd} ${monthName} ${yyyy}`;
    }

    const distinctGames = Array.from(new Set(dayClips.map((c) => c.game)));
    const gamesSummary =
      distinctGames.length <= 2
        ? distinctGames.join(', ')
        : `${distinctGames.slice(0, 2).join(', ')} +${distinctGames.length - 2}`;

    groups.push({
      dayKey,
      dayLabel,
      gamesSummary,
      clips: dayClips,
    });
  }

  return groups;
}

