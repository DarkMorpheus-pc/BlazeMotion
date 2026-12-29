import {
  AutoCaptureProfile,
  ClipBookmark,
  ExportPreset,
  GameClip,
  HotkeyBinding,
  OsdCorner,
  PipeWireAppNode,
  PipeWireBusTarget,
  RecommendationCategoryId,
  RecorderSettings,
} from '../types/clip';

export type DaemonBufferMode = 'always' | 'in-game' | 'on-demand';
export type DaemonGpuMode = 'auto' | 'manual';
export type DaemonCodecPref = 'auto' | 'hevc' | 'h264' | 'av1';
export type DaemonOutputResolution = 'native' | '1440p' | '1080p' | '720p';

export interface DaemonDisplayOutput {
  connector: string;
  gpu_id: string;
  resolution: string | null;
}

export interface DaemonAudioConfig {
  game: boolean;
  mic: boolean;
  game_device?: string | null;
  mic_device?: string | null;
  game_volume_pct?: number;
  mic_volume_pct?: number;
  separate_tracks?: boolean;
}

export interface DaemonDisplayConfig {
  monitor?: string | null;
  resolution: DaemonOutputResolution;
  show_cursor: boolean;
}

export interface DaemonGameInfo {
  key: string;
  name: string;
  steam_app_id: number | null;
  source: string;
}

export interface DaemonPendingSync {
  game: string;
  category: RecommendationCategoryId;
  ended_at_unix: number;
}

export interface DaemonActiveEncoder {
  gpu_id: string;
  encoder: string;
  render_node: string;
  connector: string;
  zero_copy: boolean;
}

export interface DaemonStatus {
  version: string;
  in_game: boolean;
  current_game: DaemonGameInfo | null;
  current_category: RecommendationCategoryId | null;
  pending_sync: DaemonPendingSync | null;
  capture_backend: string;
  buffer_mode: DaemonBufferMode;
  buffer_wanted: boolean;
  buffer_filled_secs: number;
  buffer_bytes: number;
  pending_bookmarks: number;
  active_encoder: DaemonActiveEncoder | null;
  clips_dir: string;
}

export interface DaemonHotkey {
  action: 'save-clip' | 'save-long-clip' | 'add-bookmark';
  combo: string;
}

export interface DaemonGameProfile {
  name: string;
  app_ids: string[];
  steam_app_id: number | null;
}

export interface DaemonConfig {
  replay_buffer_sec: number;
  extended_buffer_sec: number;
  post_trigger_tail_sec: number;
  bitrate_kbps: number;
  fps: number;
  audio: DaemonAudioConfig;
  display?: DaemonDisplayConfig;
  clips_dir: string | null;
  max_storage_gb: number;
  auto_delete_oldest: boolean;
  osd_enabled: boolean;
  osd_corner: OsdCorner;
  osd_sound_cue: boolean;
  stop_on_window_close: boolean;
  hotkeys: DaemonHotkey[];
  gpu: {
    mode: DaemonGpuMode;
    device: string | null;
    codec: DaemonCodecPref;
  };
  buffer_mode: DaemonBufferMode;
  games: DaemonGameProfile[];
}

export interface DaemonGpuCandidate {
  gpu: {
    id: string;
    vendor: 'intel' | 'amd' | 'nvidia' | 'other';
    kind: 'integrated' | 'discrete';
    driver: string;
    render_node: string | null;
    drives_display: boolean;
    boot_vga: boolean;
  };
  caps: Array<{
    backend: 'vaapi' | 'nvenc' | 'qsv' | 'vulkan';
    codec: 'hevc' | 'h264' | 'av1';
  }>;
  probed: boolean;
}

export interface DaemonGpuReport {
  context: {
    laptop: boolean;
    on_battery: boolean;
  };
  gpus: DaemonGpuCandidate[];
  selection: {
    gpu_id: string | null;
    cap: { backend: string; codec: string } | null;
    zero_copy: boolean;
    reason: string;
  };
}

export interface DaemonClipBookmark {
  id: string;
  time_sec: number;
  label: string;
  kind: string;
}

export interface DaemonAudioTrackState {
  id: string;
  label: string;
  volume: number;
  muted: boolean;
}

export interface DaemonClipRecord {
  id: string;
  title: string;
  game: string;
  category: RecommendationCategoryId | null;
  path: string;
  thumbnail_path: string | null;
  duration_secs: number;
  trim_start_sec: number;
  trim_end_sec: number;
  size_bytes: number;
  saved_unix: number;
  origin: string;
  favorite: boolean;
  is_edited: boolean;
  folder: string;
  playback_speed: number;
  aspect_mode: '16:9' | '9:16';
  overlay_caption: string;
  bookmarks: DaemonClipBookmark[];
  audio_tracks: DaemonAudioTrackState[];
  encoder: string;
  fps: number;
  resolution: string;
}

export interface DaemonAudioNode {
  id: number;
  name: string;
  node_name: string;
  binary: string;
  media_class: string;
  state: string;
  suggested_bus: PipeWireBusTarget;
}

export interface DaemonExportResult {
  clip_id: string;
  preset: ExportPreset['id'];
  output_path: string;
  size_bytes: number;
}

export type DaemonEvent =
  | { type: 'game_started'; game: DaemonGameInfo; category: RecommendationCategoryId }
  | { type: 'game_exited'; game: DaemonGameInfo; category: RecommendationCategoryId; played_secs: number }
  | { type: 'clip_saved'; id: string; path: string; duration_secs: number }
  | { type: 'clip_updated'; id: string }
  | { type: 'clip_deleted'; id: string }
  | { type: 'config_updated' }
  | { type: 'export_finished'; id: string; output_path: string; size_bytes: number };

interface TauriGlobal {
  core: {
    invoke: <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;
  };
  event: {
    listen: <T>(
      event: string,
      handler: (event: { payload: T }) => void
    ) => Promise<() => void>;
  };
}

function getTauri(): TauriGlobal | null {
  if (typeof window === 'undefined') return null;
  const w = window as unknown as { __TAURI__?: TauriGlobal };
  return w.__TAURI__?.core?.invoke ? w.__TAURI__ : null;
}

export function isTauriRuntime(): boolean {
  return getTauri() !== null;
}

export function mediaUrlForClip(id: string): string {
  const safe = encodeURIComponent(id);
  return isTauriRuntime() ? `blazemedia://localhost/media/${safe}` : `/api/media/${safe}`;
}

export function thumbUrlForClip(id: string): string {
  const safe = encodeURIComponent(id);
  return isTauriRuntime() ? `blazemedia://localhost/thumb/${safe}` : `/api/thumb/${safe}`;
}

export class DaemonOfflineError extends Error {
  constructor(message = 'blaze-motiond arka plan servisi çalışmıyor') {
    super(message);
    this.name = 'DaemonOfflineError';
  }
}

async function rpc<T>(payload: Record<string, unknown>): Promise<T> {
  const tauri = getTauri();
  if (tauri) {
    const json = (await tauri.core.invoke<{
      status?: string;
      data?: T;
      message?: string;
      daemonOffline?: boolean;
    }>('daemon_rpc', { payload })) as {
      status?: string;
      data?: T;
      message?: string;
      daemonOffline?: boolean;
    };
    if (json.daemonOffline) {
      throw new DaemonOfflineError(json.message);
    }
    if (json.status !== 'ok') {
      throw new Error(json.message || 'Daemon hatası');
    }
    return json.data as T;
  }

  const res = await fetch('/api/daemon/rpc', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  const json = (await res.json()) as {
    status?: string;
    data?: T;
    message?: string;
    daemonOffline?: boolean;
  };
  if (json.daemonOffline) {
    throw new DaemonOfflineError(json.message);
  }
  if (!res.ok || json.status !== 'ok') {
    throw new Error(json.message || `Daemon hatası (${res.status})`);
  }
  return json.data as T;
}

export const daemonClient = {
  getStatus: () => rpc<DaemonStatus>({ cmd: 'status' }),
  getConfig: () => rpc<DaemonConfig>({ cmd: 'get_config' }),
  setConfig: (config: DaemonConfig) => rpc<DaemonConfig>({ cmd: 'set_config', config }),
  getConfigToml: () => rpc<{ toml: string; path: string }>({ cmd: 'get_config_toml' }),
  installBinds: () => rpc<{ path: string }>({ cmd: 'install_binds' }),
  getGpus: (refresh = false) => rpc<DaemonGpuReport>({ cmd: 'get_gpus', refresh }),
  listClips: () =>
    rpc<{ clips: DaemonClipRecord[]; folders: string[] }>({ cmd: 'list_clips' }),
  updateClip: (id: string, patch: Record<string, unknown>) =>
    rpc<DaemonClipRecord>({ cmd: 'update_clip', id, patch }),
  deleteClip: (id: string) => rpc<void>({ cmd: 'delete_clip', id }),
  createFolder: (name: string) => rpc<{ folders: string[] }>({ cmd: 'create_folder', name }),
  saveClip: (long = false) =>
    rpc<{ id: string; path: string; duration_secs: number }>({ cmd: 'save_clip', long }),
  addBookmark: () => rpc<void>({ cmd: 'bookmark' }),
  testSound: () => rpc<void>({ cmd: 'test_sound' }),
  shutdownDaemon: () => rpc<void>({ cmd: 'shutdown' }),
  setBufferOn: (on: boolean) => rpc<void>({ cmd: 'buffer', on }),
  ackSync: () => rpc<void>({ cmd: 'ack_sync' }),
  listAudioNodes: () => rpc<{ nodes: DaemonAudioNode[] }>({ cmd: 'list_audio_nodes' }),
  listDisplays: () => rpc<{ displays: DaemonDisplayOutput[] }>({ cmd: 'list_displays' }),
  exportClip: (id: string, preset: ExportPreset['id']) =>
    rpc<DaemonExportResult>({ cmd: 'export_clip', id, preset }),

  fetchSteamFeed: async <T,>(
    mode: 'personalized' | 'global',
    category: string,
    basedOnGame: string,
    forceRefresh: boolean
  ): Promise<T> => {
    const tauri = getTauri();
    if (tauri) {
      if (mode === 'personalized') {
        return tauri.core.invoke<T>('steam_recommendations', {
          category,
          basedOn: basedOnGame,
          refresh: forceRefresh,
        });
      }
      return tauri.core.invoke<T>('steam_trending', { refresh: forceRefresh });
    }
    const endpoint =
      mode === 'personalized'
        ? `/api/steam/recommendations?category=${encodeURIComponent(
            category
          )}&basedOn=${encodeURIComponent(basedOnGame)}${
            forceRefresh ? '&refresh=1' : ''
          }`
        : forceRefresh
        ? '/api/steam/trending?refresh=1'
        : '/api/steam/trending';
    const res = await fetch(endpoint, { headers: { Accept: 'application/json' } });
    if (!res.ok) {
      const errBody = (await res.json().catch(() => null)) as {
        offline?: boolean;
        error?: string;
      } | null;
      const err = new Error(
        errBody?.error || 'Steam mağaza verisi alınamadı'
      ) as Error & { offline?: boolean };
      err.offline = res.status === 503 || Boolean(errBody?.offline);
      throw err;
    }
    return (await res.json()) as T;
  },

  fetchSteamGameDetails: async <T,>(appId: number): Promise<T | null> => {
    const tauri = getTauri();
    if (tauri) {
      try {
        return await tauri.core.invoke<T>('steam_game_details', { appId });
      } catch {
        return null;
      }
    }
    const res = await fetch(`/api/steam/game/${appId}`);
    if (!res.ok) return null;
    return (await res.json()) as T;
  },

  subscribeEvents: (
    onEvent: (ev: DaemonEvent) => void,
    onConnectionChange: (online: boolean) => void
  ): (() => void) => {
    const tauri = getTauri();
    if (tauri && tauri.event?.listen) {
      let disposed = false;
      const unlisteners: Array<() => void> = [];
      tauri.event
        .listen<DaemonEvent>('daemon-event', (e) => {
          if (!disposed) onEvent(e.payload);
        })
        .then((u) => {
          if (disposed) u();
          else unlisteners.push(u);
        })
        .catch(() => {});
      tauri.event
        .listen<boolean>('daemon-status', (e) => {
          if (!disposed) onConnectionChange(Boolean(e.payload));
        })
        .then((u) => {
          if (disposed) u();
          else unlisteners.push(u);
        })
        .catch(() => {});
      return () => {
        disposed = true;
        unlisteners.forEach((u) => u());
      };
    }

    let closed = false;
    let es: EventSource | null = null;
    let reconnectTimer: number | null = null;

    const connect = () => {
      if (closed) return;
      es = new EventSource('/api/daemon/events');
      es.addEventListener('connected', () => {
        onConnectionChange(true);
      });
      es.addEventListener('daemon', (e) => {
        try {
          const parsed = JSON.parse((e as MessageEvent).data) as DaemonEvent;
          onEvent(parsed);
        } catch {
          // ignore malformed line
        }
      });
      es.addEventListener('offline', () => {
        onConnectionChange(false);
        es?.close();
        if (!closed) {
          reconnectTimer = window.setTimeout(connect, 3000);
        }
      });
      es.onerror = () => {
        onConnectionChange(false);
        es?.close();
        if (!closed) {
          reconnectTimer = window.setTimeout(connect, 3000);
        }
      };
    };

    connect();
    return () => {
      closed = true;
      if (reconnectTimer !== null) window.clearTimeout(reconnectTimer);
      es?.close();
    };
  },
};

// ---- Adapters between Daemon types and UI types ----

function formatRelativeTime(unixSec: number): string {
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - unixSec);
  if (diff < 60) return 'Az önce';
  if (diff < 3600) return `${Math.floor(diff / 60)} dk önce`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} sa önce`;
  return `${Math.floor(diff / 86400)} gün önce`;
}

export function daemonClipToUi(c: DaemonClipRecord): GameClip {
  const durationSec = Math.max(1, Math.round(c.duration_secs));
  const sizeMB = Math.max(0.1, Math.round((c.size_bytes / (1024 * 1024)) * 10) / 10);
  const fpsVal = ([30, 60, 120, 144] as const).includes(c.fps as 30 | 60 | 120 | 144)
    ? (c.fps as 30 | 60 | 120 | 144)
    : 60;
  const resVal = (['1280x720', '1920x1080', '2560x1440', '3840x2160'] as const).includes(
    c.resolution as '1280x720' | '1920x1080' | '2560x1440' | '3840x2160'
  )
    ? (c.resolution as '1280x720' | '1920x1080' | '2560x1440' | '3840x2160')
    : '1920x1080';
  const spd = ([0.5, 1, 1.5, 2] as const).find(
    (s) => Math.abs(s - c.playback_speed) < 0.05
  ) ?? 1;

  const bookmarks: ClipBookmark[] = c.bookmarks.map((b) => ({
    id: b.id,
    timeSec: b.time_sec,
    label: b.label,
    kind: (['kill', 'clutch', 'objective', 'manual'] as const).includes(
      b.kind as ClipBookmark['kind']
    )
      ? (b.kind as ClipBookmark['kind'])
      : 'manual',
  }));

  return {
    id: c.id,
    title: c.title,
    game: c.game,
    processName: c.encoder,
    thumbnailUrl: c.thumbnail_path ? thumbUrlForClip(c.id) : '',
    videoBlobUrl: mediaUrlForClip(c.id),
    durationSec,
    trimStartSec: Math.min(durationSec, Math.max(0, c.trim_start_sec)),
    trimEndSec:
      c.trim_end_sec > c.trim_start_sec
        ? Math.min(durationSec, c.trim_end_sec)
        : durationSec,
    resolution: resVal,
    fps: fpsVal,
    encoder: c.encoder,
    sizeMB,
    createdAtIso: new Date(c.saved_unix * 1000).toISOString(),
    relativeTimeLabel: formatRelativeTime(c.saved_unix),
    origin: (['hotkey', 'auto', 'session', 'webrtc'] as const).includes(
      c.origin as GameClip['origin']
    )
      ? (c.origin as GameClip['origin'])
      : 'hotkey',
    favorite: c.favorite,
    isEdited: c.is_edited,
    folder: c.folder,
    playbackSpeed: spd,
    aspectMode: c.aspect_mode === '9:16' ? '9:16' : '16:9',
    overlayCaption: c.overlay_caption,
    bookmarks,
    audioTracks: c.audio_tracks.map((t) => ({
      id: (t.id === 'mic' ? 'mic' : t.id === 'chat' ? 'chat' : 'game') as 'game' | 'mic' | 'chat',
      label: t.label,
      pipewireNode: t.id === 'mic' ? 'default-source' : 'default-sink.monitor',
      volume: t.volume,
      muted: t.muted,
      peaks: [],
    })),
    localFilePath: c.path,
  };
}

export function daemonConfigToSettings(
  cfg: DaemonConfig,
  clipsDirFallback: string
): RecorderSettings {
  const findHk = (action: DaemonHotkey['action'], def: string) =>
    cfg.hotkeys.find((h) => h.action === action)?.combo ?? def;
  const hotkeys: HotkeyBinding[] = [
    {
      id: 'save-clip',
      label: 'Son anları kaydet',
      description: 'Döngüsel RAM tamponunu diske MP4 olarak yazar (Niri global kısayol)',
      combo: findHk('save-clip', 'F8'),
    },
    {
      id: 'save-long-clip',
      label: 'Uzun tamponu kaydet',
      description: 'Genişletilmiş geriye dönük pencereyi tek seferde kaydeder',
      combo: findHk('save-long-clip', 'SHIFT+F8'),
    },
    {
      id: 'add-bookmark',
      label: 'Canlı işaret bırak',
      description: 'Sonraki klibin zaman çizelgesine işaret ekler',
      combo: findHk('add-bookmark', 'F10'),
    },
  ];
  const fpsVal = ([30, 60, 120, 144] as const).includes(cfg.fps as 30 | 60 | 120 | 144)
    ? (cfg.fps as 30 | 60 | 120 | 144)
    : 60;

  return {
    captureMode: 'replay-buffer',
    displayBackend: 'wayland-pipewire',
    encoder: cfg.gpu.codec === 'av1' ? 'vaapi-av1' : 'vaapi-hevc',
    rateControl: 'CBR',
    resolution: '1920x1080',
    fps: fpsVal,
    bitrateMbps: Math.max(1, Math.round(cfg.bitrate_kbps / 1000)),
    replayBufferSec: cfg.replay_buffer_sec,
    extendedBufferSec: cfg.extended_buffer_sec,
    postTriggerTailSec: cfg.post_trigger_tail_sec,
    instantSaveOnPress: cfg.post_trigger_tail_sec === 0,
    bufferStorage: 'ram-shm',
    storageDirectory: cfg.clips_dir || clipsDirFallback,
    maxStorageQuotaGB: cfg.max_storage_gb,
    autoDeleteOldest: cfg.auto_delete_oldest,
    rnnoiseEnabled: false,
    micNoiseGateDb: -42,
    voiceClipTrigger: false,
    osdEnabled: cfg.osd_enabled,
    osdCorner: cfg.osd_corner,
    osdSoundCue: cfg.osd_sound_cue,
    stopOnWindowClose: cfg.stop_on_window_close ?? true,
    hotkeys,
  };
}

export function daemonAudioNodesToUi(nodes: DaemonAudioNode[]): PipeWireAppNode[] {
  return nodes.map((n) => ({
    id: String(n.id),
    appName: `${n.name} (${n.state})`,
    binary: `${n.media_class} · ${n.binary}`,
    activeDb: n.state === 'running' ? -12 : -60,
    assignedBus: n.suggested_bus,
  }));
}

export function daemonGamesToProfiles(games: DaemonGameProfile[]): AutoCaptureProfile[] {
  return games.map((g, i) => ({
    id: `cfg-game-${i}-${g.name}`,
    game: g.name,
    binaryName: g.app_ids.join(', ') || (g.steam_app_id ? `steam_app_${g.steam_app_id}` : ''),
    runtime: 'Steam Linux Runtime',
    hookMethod: 'PipeWire Pencere Kancası',
    enabled: true,
    triggers: ['Niri pencere açılışı / kapanışı (otomatik oturum)'],
    leadSec: 30,
    trailSec: 0,
  }));
}
