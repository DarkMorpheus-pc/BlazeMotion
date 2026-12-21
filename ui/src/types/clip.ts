export enum ActiveSection {
  HomeRecorder = 'home-recorder',
  TrendingGames = 'trending-games',
  Library = 'library',
  Editor = 'editor',
  AudioMixer = 'audio-mixer',
  AutoCapture = 'auto-capture',
}

export type CaptureOrigin = 'hotkey' | 'auto' | 'session' | 'webrtc';

export type AspectMode = '16:9' | '9:16';

export interface ClipBookmark {
  id: string;
  timeSec: number;
  label: string;
  kind: 'kill' | 'clutch' | 'objective' | 'manual';
}

export interface AudioTrackMix {
  id: 'game' | 'mic' | 'chat';
  label: string;
  pipewireNode: string;
  volume: number; // 0 to 150
  muted: boolean;
  peaks: number[]; // normalized 0.1 - 1.0 waveform bars
}

export interface GameClip {
  id: string;
  title: string;
  game: string;
  processName: string;
  thumbnailUrl: string;
  videoBlobUrl?: string;
  durationSec: number;
  trimStartSec: number;
  trimEndSec: number;
  resolution: '1280x720' | '1920x1080' | '2560x1440' | '3840x2160';
  fps: 30 | 60 | 120 | 144;
  encoder: string;
  sizeMB: number;
  createdAtIso: string;
  relativeTimeLabel: string;
  origin: CaptureOrigin;
  favorite: boolean;
  isEdited: boolean;
  folder: string;
  playbackSpeed: 0.5 | 1 | 1.5 | 2;
  aspectMode: AspectMode;
  overlayCaption: string;
  bookmarks: ClipBookmark[];
  audioTracks: AudioTrackMix[];
  localFilePath: string;
}

export type ClipStatusFilter = 'all' | 'favorites' | 'auto' | 'edited';
export type ClipSortBy = 'newest' | 'duration' | 'size';

export interface LibraryFilterState {
  query: string;
  game: string;
  status: ClipStatusFilter;
  folder: string;
  sortBy: ClipSortBy;
}

export interface AutoCaptureProfile {
  id: string;
  game: string;
  binaryName: string;
  runtime: 'Native Vulkan' | 'Proton-GE 9' | 'Steam Linux Runtime' | 'Lutris Wine';
  hookMethod: 'Game State Integration' | 'MangoHud / Log IPC' | 'PipeWire Pencere Kancası';
  enabled: boolean;
  triggers: string[];
  leadSec: number;
  trailSec: number;
}

export type PipeWireBusTarget = 'game' | 'mic' | 'chat' | 'excluded';

export interface PipeWireAppNode {
  id: string;
  appName: string;
  binary: string;
  activeDb: number;
  assignedBus: PipeWireBusTarget;
}

export type CaptureWorkflowMode = 'replay-buffer' | 'full-session' | 'hybrid';
export type RateControlMode = 'CBR' | 'VBR' | 'CQP';
export type DisplayBackend = 'wayland-pipewire' | 'kms-drm' | 'x11-nvfbc';
export type GpuEncoderId = 'vaapi-hevc' | 'vaapi-av1' | 'nvenc-h264' | 'nvenc-av1' | 'vulkan-h264';
export type BufferStorageMode = 'ram-shm' | 'disk-tmpfs';
export type OsdCorner = 'top-right' | 'top-left' | 'bottom-right' | 'bottom-left';

export type HotkeyActionId =
  | 'save-clip'
  | 'save-long-clip'
  | 'toggle-session'
  | 'add-bookmark'
  | 'toggle-mic'
  | 'take-screenshot';

export interface HotkeyBinding {
  id: HotkeyActionId;
  label: string;
  description: string;
  combo: string;
}

export interface RecorderSettings {
  captureMode: CaptureWorkflowMode;
  displayBackend: DisplayBackend;
  encoder: GpuEncoderId;
  rateControl: RateControlMode;
  resolution: '1280x720' | '1920x1080' | '2560x1440' | '3840x2160';
  fps: 30 | 60 | 120 | 144;
  bitrateMbps: number;
  replayBufferSec: number; // Primary F8 retroactive window (e.g. 30s, 60s, 120s...)
  extendedBufferSec: number; // Secondary Shift+F8 extended retroactive window (e.g. 120s, 180s)
  postTriggerTailSec: number; // Optional extra tail captured after pressing F8 (0 - 15s)
  instantSaveOnPress: boolean;
  bufferStorage: BufferStorageMode;
  storageDirectory: string;
  maxStorageQuotaGB: number;
  autoDeleteOldest: boolean;
  rnnoiseEnabled: boolean;
  micNoiseGateDb: number;
  voiceClipTrigger: boolean;
  osdEnabled: boolean;
  osdCorner: OsdCorner;
  osdSoundCue: boolean;
  stopOnWindowClose: boolean;
  hotkeys: HotkeyBinding[];
}

export interface ExportPreset {
  id: 'discord-10' | 'discord-25' | 'shorts-vertical' | 'lossless-mkv';
  label: string;
  subtitle: string;
  targetSizeMB: number | null;
  container: 'MP4 (H.264)' | 'MP4 (HEVC)' | 'MKV (AV1)';
  recommendedAspect: AspectMode;
}

export interface AmbientRgbColor {
  r: number;
  g: number;
  b: number;
}

export interface SteamGameItem {
  appId: number;
  name: string;
  headerImage: string;
  capsuleImage: string;
  screenshots: string[];
  shortDescription: string;
  genres: string[];
  priceLabel: string;
  discountPercent: number;
  linuxNative: boolean;
  windowsAvailable: boolean;
  storeUrl: string;
  categoryTag: 'trend' | 'new_release' | 'top_seller';
}

export interface SteamTrendingResponse {
  fetchedAtIso: string;
  sourceUrl: string;
  cached: boolean;
  featured: SteamGameItem[];
  discover: SteamGameItem[];
}

export type RecommendationCategoryId =
  | 'open-world'
  | 'tactical-fps'
  | 'souls-arpg'
  | 'sim-racing'
  | 'strategy-moba';

export interface DetectedPlayedGame {
  game: string;
  processName: string;
  clipCount: number;
  categoryId: RecommendationCategoryId;
  categoryLabel: string;
  lastPlayedIso: string;
}

export interface PostGameSyncState {
  isInGame: boolean;
  activeGame: string;
  pendingSyncGame: string | null;
  lastSyncedGame: string;
  lastSyncedCategory: RecommendationCategoryId;
  lastSyncedAtLabel: string;
}

export interface SteamRecommendationResponse {
  fetchedAtIso: string;
  categoryId: RecommendationCategoryId;
  categoryLabel: string;
  basedOnGame: string;
  cached: boolean;
  featured: SteamGameItem[];
  discover: SteamGameItem[];
}


