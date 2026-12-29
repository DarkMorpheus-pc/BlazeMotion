import React, { useEffect, useMemo, useState } from 'react';
import {
  ArrowRight,
  Check,
  Copy,
  Cpu,
  Download,
  Headphones,
  Layers,
  Mic,
  MicOff,
  Monitor,
  MousePointer,
  Power,
  RefreshCw,
  Volume2,
} from 'lucide-react';
import {
  DaemonAudioConfig,
  DaemonAudioNode,
  DaemonBufferMode,
  DaemonCodecPref,
  DaemonConfig,
  DaemonDisplayConfig,
  DaemonDisplayOutput,
  DaemonGpuMode,
  DaemonGpuReport,
  DaemonOutputResolution,
} from '../api/daemonClient';
import { GameClip, HotkeyBinding, RecorderSettings } from '../types/clip';
import {
  calculateReplayBufferRamMB,
  calculateRingBufferTimelineGeometry,
  clampBufferDurationSec,
  detectHotkeyConflict,
  formatBufferDurationLabel,
  formatTimecode,
} from '../utils/clipLogic';

interface SettingsViewProps {
  settings: RecorderSettings;
  daemonOnline: boolean;
  daemonConfig: DaemonConfig | null;
  daemonConfigToml: { toml: string; path: string } | null;
  gpuReport: DaemonGpuReport | null;
  audioNodes: DaemonAudioNode[];
  displays: DaemonDisplayOutput[];
  isInGame: boolean;
  isRecording: boolean;
  isSavingClip: boolean;
  isProbingGpus: boolean;
  isRefreshingAudio: boolean;
  isRefreshingDisplays: boolean;
  recentClips: GameClip[];
  pendingBookmarksCount: number;
  onUpdateSettings: (patch: Partial<RecorderSettings>) => void;
  onUpdateDaemonConfig: (patch: Partial<DaemonConfig>) => void;
  onUpdateAudioConfig: (patch: Partial<DaemonAudioConfig>, toastTitle?: string) => void;
  onUpdateDisplayConfig: (patch: Partial<DaemonDisplayConfig>, toastTitle?: string) => void;
  onUpdateHotkey: (id: HotkeyBinding['id'], newCombo: string) => void;
  onInstallNiriBinds: () => void;
  onTestSoundCue: () => void;
  onRefreshGpus: () => void;
  onRefreshAudioNodes: () => void;
  onRefreshDisplays: () => void;
  onResetDefaults: () => void;
  onQuickSaveBuffer: (long?: boolean) => void;
  onOpenGallery: () => void;
  onOpenClipInEditor: (clipId: string) => void;
}

const RETROACTIVE_PRESETS: { sec: number; label: string }[] = [
  { sec: 15, label: '15 sn' },
  { sec: 30, label: '30 sn' },
  { sec: 45, label: '45 sn' },
  { sec: 60, label: '1 dk' },
  { sec: 90, label: '1.5 dk' },
  { sec: 120, label: '2 dk' },
  { sec: 180, label: '3 dk' },
  { sec: 300, label: '5 dk' },
];

const BUFFER_MODES: {
  id: DaemonBufferMode;
  title: string;
  desc: string;
}[] = [
  {
    id: 'always',
    title: 'Her zaman açık',
    desc: 'Blaze Motion çalıştığı sürece hem masaüstünde hem oyunda tampon aktif kalır',
  },
  {
    id: 'in-game',
    title: 'Yalnızca oyunda',
    desc: 'Niri oyun penceresi algıladığında tamponu otomatik başlatır, çıkınca durdurur',
  },
  {
    id: 'on-demand',
    title: 'Talep üzerine',
    desc: 'Yalnızca kenar çubuğundan veya blazectl buffer on ile açtığınızda kayıt tutar',
  },
];

const RESOLUTION_OPTIONS: {
  id: DaemonOutputResolution;
  label: string;
}[] = [
  { id: 'native', label: 'Doğal' },
  { id: '1440p', label: '1440p' },
  { id: '1080p', label: '1080p' },
  { id: '720p', label: '720p' },
];

export const SettingsView: React.FC<SettingsViewProps> = ({
  settings,
  daemonOnline,
  daemonConfig,
  daemonConfigToml,
  gpuReport,
  audioNodes,
  displays,
  isInGame,
  isRecording,
  isSavingClip,
  isProbingGpus,
  isRefreshingAudio,
  isRefreshingDisplays,
  recentClips,
  pendingBookmarksCount,
  onUpdateSettings,
  onUpdateDaemonConfig,
  onUpdateAudioConfig,
  onUpdateDisplayConfig,
  onUpdateHotkey,
  onInstallNiriBinds,
  onTestSoundCue,
  onRefreshGpus,
  onRefreshAudioNodes,
  onRefreshDisplays,
  onResetDefaults,
  onQuickSaveBuffer,
  onOpenGallery,
  onOpenClipInEditor,
}) => {
  const [listeningHotkeyId, setListeningHotkeyId] = useState<
    HotkeyBinding['id'] | null
  >(null);
  const [conflictWarning, setConflictWarning] = useState<string | null>(null);
  const [customSecInput, setCustomSecInput] = useState<string>(
    String(settings.replayBufferSec)
  );
  const [bufferSliderDraft, setBufferSliderDraft] = useState<number>(
    Math.min(600, settings.replayBufferSec)
  );
  const [bitrateDraft, setBitrateDraft] = useState<number>(settings.bitrateMbps);
  const [quotaDraft, setQuotaDraft] = useState<string>(
    String(settings.maxStorageQuotaGB)
  );
  const [storageDirDraft, setStorageDirDraft] = useState<string>(
    settings.storageDirectory
  );
  const [showRustToml, setShowRustToml] = useState(false);
  const [copiedToml, setCopiedToml] = useState(false);

  const gameAudioEnabled = daemonConfig?.audio.game ?? true;
  const micAudioEnabled = daemonConfig?.audio.mic ?? false;
  const gameDevice = daemonConfig?.audio.game_device ?? '';
  const micDevice = daemonConfig?.audio.mic_device ?? '';
  const gameVolumePct = daemonConfig?.audio.game_volume_pct ?? 100;
  const micVolumePct = daemonConfig?.audio.mic_volume_pct ?? 100;
  const separateTracks = daemonConfig?.audio.separate_tracks ?? false;

  const displayMonitor = daemonConfig?.display?.monitor ?? '';
  const displayResolution: DaemonOutputResolution =
    daemonConfig?.display?.resolution ?? 'native';
  const showCursor = daemonConfig?.display?.show_cursor ?? true;

  const [gameVolDraft, setGameVolDraft] = useState<number>(gameVolumePct);
  const [micVolDraft, setMicVolDraft] = useState<number>(micVolumePct);

  useEffect(() => {
    setGameVolDraft(gameVolumePct);
  }, [gameVolumePct]);

  useEffect(() => {
    setMicVolDraft(micVolumePct);
  }, [micVolumePct]);

  const outputDevices = useMemo(
    () => audioNodes.filter((n) => n.media_class === 'Audio/Sink'),
    [audioNodes]
  );
  const inputDevices = useMemo(
    () => audioNodes.filter((n) => n.media_class === 'Audio/Source'),
    [audioNodes]
  );

  const audioModeSummary = !gameAudioEnabled && !micAudioEnabled
    ? 'Sessiz kayıt'
    : gameAudioEnabled && micAudioEnabled
    ? separateTracks
      ? 'Masaüstü + Mikrofon · Ayrı izler (2 kanal)'
      : 'Masaüstü + Mikrofon · Tek izde canlı miks'
    : micAudioEnabled
    ? 'Yalnızca mikrofon'
    : 'Yalnızca masaüstü sesi';

  useEffect(() => {
    setCustomSecInput(String(settings.replayBufferSec));
    setBufferSliderDraft(Math.min(600, settings.replayBufferSec));
  }, [settings.replayBufferSec]);

  useEffect(() => {
    setBitrateDraft(settings.bitrateMbps);
  }, [settings.bitrateMbps]);

  useEffect(() => {
    setQuotaDraft(String(settings.maxStorageQuotaGB));
  }, [settings.maxStorageQuotaGB]);

  useEffect(() => {
    setStorageDirDraft(settings.storageDirectory);
  }, [settings.storageDirectory]);

  useEffect(() => {
    if (!listeningHotkeyId) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.key === 'Escape') {
        setListeningHotkeyId(null);
        return;
      }

      if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) {
        return;
      }

      const parts: string[] = [];
      if (e.ctrlKey) parts.push('Ctrl');
      if (e.altKey) parts.push('Alt');
      if (e.shiftKey) parts.push('Shift');

      const mainKey = e.key.length === 1 ? e.key.toUpperCase() : e.key;
      parts.push(mainKey);
      const combo = parts.join('+');

      const conflict = detectHotkeyConflict(
        settings.hotkeys,
        listeningHotkeyId,
        combo
      );
      if (conflict) {
        setConflictWarning(
          `${combo} tuşu zaten "${conflict.label}" eylemine atanmış`
        );
        setListeningHotkeyId(null);
        return;
      }

      setConflictWarning(null);
      onUpdateHotkey(listeningHotkeyId, combo);
      setListeningHotkeyId(null);
    };

    window.addEventListener('keydown', handleKeyDown, true);
    return () => window.removeEventListener('keydown', handleKeyDown, true);
  }, [listeningHotkeyId, settings.hotkeys, onUpdateHotkey]);

  const maxActiveRingSec = Math.max(
    settings.replayBufferSec,
    settings.extendedBufferSec
  );
  const primaryClipMB = calculateReplayBufferRamMB(
    settings.bitrateMbps,
    settings.replayBufferSec + settings.postTriggerTailSec,
    2
  );
  const totalRingRamMB = calculateReplayBufferRamMB(
    settings.bitrateMbps,
    maxActiveRingSec + settings.postTriggerTailSec,
    2
  );

  const primaryHotkey =
    settings.hotkeys.find((h) => h.id === 'save-clip')?.combo ?? 'F8';
  const longHotkey =
    settings.hotkeys.find((h) => h.id === 'save-long-clip')?.combo ??
    'Shift+F8';

  const bufferMode: DaemonBufferMode = daemonConfig?.buffer_mode ?? 'in-game';
  const activeModeInfo =
    BUFFER_MODES.find((m) => m.id === bufferMode) ?? BUFFER_MODES[0];

  const ruler = calculateRingBufferTimelineGeometry(
    settings.replayBufferSec,
    settings.extendedBufferSec,
    settings.postTriggerTailSec
  );

  const tomlText =
    daemonConfigToml?.toml ?? '# blaze-motiond bağlı değil; config.toml okunamadı';
  const tomlPath =
    daemonConfigToml?.path ?? '~/.config/blaze-motion/config.toml';

  const handleApplyCustomSeconds = () => {
    const parsed = Number(customSecInput);
    const clamped = clampBufferDurationSec(parsed);
    setCustomSecInput(String(clamped));
    onUpdateSettings({
      replayBufferSec: clamped,
      extendedBufferSec: Math.max(settings.extendedBufferSec, clamped),
    });
  };

  const handleCopyToml = async () => {
    try {
      await navigator.clipboard.writeText(tomlText);
    } catch {
      // Ignore clipboard error in restricted frames
    }
    setCopiedToml(true);
    setTimeout(() => setCopiedToml(false), 2000);
  };

  const gpuMode: DaemonGpuMode = daemonConfig?.gpu.mode ?? 'auto';
  const gpuDevice: string = daemonConfig?.gpu.device ?? '';
  const gpuCodec: DaemonCodecPref = daemonConfig?.gpu.codec ?? 'auto';

  return (
    <div className="p-6 max-w-[1440px] mx-auto space-y-6">
      <div className="flex flex-col md:flex-row md:items-end justify-between gap-4 pb-5 border-b border-white/[0.08]">
        <div>
          <h1 className="text-xl font-medium tracking-tight text-[#F4F1EC] text-balance">
            Kayıt ve kısayollar
          </h1>
          <p className="text-[13px] text-[#A6A19B] mt-1">
            Son anları arka planda RAM tamponunda tutar; kısayola bastığınızda yeniden kodlamadan diske yazar
          </p>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <button
            type="button"
            onClick={() => setShowRustToml((v) => !v)}
            aria-expanded={showRustToml}
            className={`h-8 px-3 rounded-lg border text-xs font-mono transition-colors duration-150 whitespace-nowrap shrink-0 ${
              showRustToml
                ? 'surface-active border-white/[0.14] text-[#F4F1EC]'
                : 'bg-[#1A1918] hover:bg-[#222120] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC]'
            }`}
          >
            config.toml
          </button>
          <button
            type="button"
            disabled={!daemonOnline}
            onClick={() => {
              setConflictWarning(null);
              onResetDefaults();
            }}
            className="h-8 px-3 rounded-lg bg-[#1A1918] hover:bg-[#222120] disabled:opacity-40 border border-white/[0.08] text-xs font-medium text-[#A6A19B] hover:text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap shrink-0"
          >
            Varsayılanlara sıfırla
          </button>
        </div>
      </div>

      {showRustToml && (
        <section
          aria-label="Rust arka plan servisi config.toml içeriği"
          className="bg-[#1A1918] border border-white/[0.08] rounded-xl p-4 space-y-3"
        >
          <div className="flex items-center justify-between text-xs">
            <span className="font-mono text-[#A6A19B]">{tomlPath}</span>
            <button
              type="button"
              onClick={handleCopyToml}
              className="text-[#DE836C] hover:text-[#F4F1EC] font-medium flex items-center gap-1.5 transition-colors duration-150"
            >
              {copiedToml ? (
                <>
                  <Check className="w-4 h-4" strokeWidth={1.5} />
                  <span>Kopyalandı</span>
                </>
              ) : (
                <>
                  <Copy className="w-4 h-4" strokeWidth={1.5} />
                  <span>Kopyala</span>
                </>
              )}
            </button>
          </div>
          <pre
            data-testid="live-config-toml"
            className="p-4 rounded-lg bg-[#131312] border border-white/[0.08] text-xs font-mono text-[#A6A19B] overflow-x-auto leading-relaxed"
          >
            {tomlText}
          </pre>
        </section>
      )}

      <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
        {/* LEFT 7 COLUMNS */}
        <div className="lg:col-span-7 space-y-6">
          {/* 1. Retroactive Buffer Panel + Buffer Policy Mode */}
          <section
            aria-label="Geriye dönük klip zaman penceresi ayarları"
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 space-y-5"
          >
            <div className="flex flex-col sm:flex-row sm:items-baseline justify-between gap-2">
              <h2 className="text-sm font-medium text-[#F4F1EC]">
                Geriye dönük klip penceresi
              </h2>
              <span className="text-xs font-mono tabular-nums text-[#DE836C] whitespace-nowrap">
                Son {formatBufferDurationLabel(settings.replayBufferSec)}
                {settings.postTriggerTailSec > 0
                  ? ` + ${settings.postTriggerTailSec} sn kuyruk`
                  : ''}
              </span>
            </div>

            {/* Real Daemon Buffer Policy Mode */}
            <div className="space-y-2">
              <span className="block text-xs text-[#A6A19B]">
                Tampon çalışma politikası (buffer_mode)
              </span>
              <div
                role="group"
                aria-label="Tampon çalışma politikası"
                className="grid grid-cols-3 gap-1 p-1 bg-[#131312] border border-white/[0.08] rounded-lg"
              >
                {BUFFER_MODES.map((mode) => {
                  const active = bufferMode === mode.id;
                  return (
                    <button
                      key={mode.id}
                      type="button"
                      disabled={!daemonOnline}
                      onClick={() => onUpdateDaemonConfig({ buffer_mode: mode.id })}
                      aria-pressed={active}
                      className={`h-8 px-3 rounded-[6px] text-xs transition-colors duration-150 whitespace-nowrap truncate disabled:opacity-40 ${
                        active
                          ? 'surface-active font-medium text-[#F4F1EC]'
                          : 'font-normal text-[#A6A19B] hover:text-[#F4F1EC]'
                      }`}
                    >
                      {mode.title}
                    </button>
                  );
                })}
              </div>
              <p className="text-xs text-[#75706A]">{activeModeInfo.desc}</p>
            </div>

            {/* Ring-Buffer Timeline Ruler */}
            <div className="space-y-2 pt-1">
              <div className="flex items-center justify-between text-xs text-[#A6A19B]">
                <span>Bellekte tutulan zaman ekseni</span>
                <span className="font-mono tabular-nums text-[#75706A]">
                  tmpfs · ~{totalRingRamMB} MB
                </span>
              </div>

              <div
                aria-label="Döngüsel RAM tamponu zaman cetveli"
                className="relative h-10 rounded-lg bg-[#131312] border border-white/[0.08] overflow-hidden select-none"
              >
                <div className="absolute inset-0 flex justify-between px-3 pointer-events-none">
                  {[0, 1, 2, 3, 4, 5].map((tick) => (
                    <span key={tick} className="w-px h-full bg-white/[0.04]" />
                  ))}
                </div>
                <div
                  className="absolute top-2 bottom-2 bg-[#292826] border-l border-white/[0.18] rounded-l-[4px]"
                  style={{
                    left: `${ruler.extendedStartPct}%`,
                    width: `${Math.max(0, ruler.triggerPct - ruler.extendedStartPct)}%`,
                  }}
                />
                <div
                  className="absolute top-2 bottom-2 bg-[#C86850]/85 border-l-2 border-[#F4F1EC]/70 rounded-l-[4px]"
                  style={{
                    left: `${ruler.primaryStartPct}%`,
                    width: `${Math.max(1, ruler.triggerPct - ruler.primaryStartPct)}%`,
                  }}
                />
                {settings.postTriggerTailSec > 0 && (
                  <div
                    className="absolute top-2 bottom-2 bg-[#C86850]/35 border-r border-[#DE836C]/60 rounded-r-[4px]"
                    style={{
                      left: `${ruler.triggerPct}%`,
                      width: `${ruler.tailWidthPct}%`,
                    }}
                  />
                )}
                <div
                  className="absolute top-0 bottom-0 w-0.5 bg-[#F4F1EC]"
                  style={{ left: `${ruler.triggerPct}%` }}
                />
              </div>

              <div className="flex items-center justify-between text-[11px] font-mono tabular-nums text-[#75706A]">
                <span>
                  -{formatBufferDurationLabel(settings.extendedBufferSec, true)} ({longHotkey})
                </span>
                <span className="text-[#DE836C]">
                  -{formatBufferDurationLabel(settings.replayBufferSec, true)} ({primaryHotkey})
                </span>
                <span className="text-[#F4F1EC]">
                  0 sn tetik
                  {settings.postTriggerTailSec > 0
                    ? ` · +${settings.postTriggerTailSec} sn`
                    : ''}
                  {pendingBookmarksCount > 0 ? ` · ${pendingBookmarksCount} işaret` : ''}
                </span>
              </div>
            </div>

            {/* Instant Duration Presets */}
            <div className="space-y-2">
              <span className="block text-xs text-[#A6A19B]">
                Hızlı geçmiş süresi ({primaryHotkey})
              </span>
              <div
                role="group"
                aria-label="Hızlı geriye dönük süre seçenekleri"
                className="grid grid-cols-4 sm:grid-cols-8 gap-2"
              >
                {RETROACTIVE_PRESETS.map((preset) => {
                  const isSelected = settings.replayBufferSec === preset.sec;
                  return (
                    <button
                      key={preset.sec}
                      type="button"
                      disabled={!daemonOnline}
                      onClick={() =>
                        onUpdateSettings({
                          replayBufferSec: preset.sec,
                          extendedBufferSec: Math.max(
                            settings.extendedBufferSec,
                            preset.sec
                          ),
                        })
                      }
                      aria-pressed={isSelected}
                      className={`h-8 px-2 rounded-lg border text-xs font-mono tabular-nums transition-colors duration-150 whitespace-nowrap disabled:opacity-40 ${
                        isSelected
                          ? 'surface-active border-[#C86850]/75 text-[#F4F1EC] font-medium'
                          : 'bg-[#131312] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC] hover:border-white/[0.16]'
                      }`}
                    >
                      {preset.label}
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Fine slider + custom seconds */}
            <div className="grid grid-cols-1 sm:grid-cols-12 gap-4 items-end">
              <div className="sm:col-span-8 space-y-2">
                <div className="flex justify-between text-xs">
                  <label htmlFor="buffer-sec-slider" className="text-[#A6A19B]">
                    Hassas süre ayarı (5 sn – 600 sn)
                  </label>
                  <span className="font-mono tabular-nums text-[#F4F1EC]">
                    {bufferSliderDraft} sn
                  </span>
                </div>
                <input
                  id="buffer-sec-slider"
                  type="range"
                  disabled={!daemonOnline}
                  min={5}
                  max={600}
                  step={5}
                  value={bufferSliderDraft}
                  onChange={(e) => setBufferSliderDraft(Number(e.target.value))}
                  onPointerUp={() => {
                    if (bufferSliderDraft !== settings.replayBufferSec) {
                      onUpdateSettings({
                        replayBufferSec: bufferSliderDraft,
                        extendedBufferSec: Math.max(settings.extendedBufferSec, bufferSliderDraft),
                      });
                    }
                  }}
                  onKeyUp={() => {
                    if (bufferSliderDraft !== settings.replayBufferSec) {
                      onUpdateSettings({
                        replayBufferSec: bufferSliderDraft,
                        extendedBufferSec: Math.max(settings.extendedBufferSec, bufferSliderDraft),
                      });
                    }
                  }}
                  className="w-full accent-[#C86850]"
                />
              </div>

              <div className="sm:col-span-4 space-y-1">
                <label htmlFor="custom-buffer-sec" className="block text-xs text-[#A6A19B]">
                  Özel saniye
                </label>
                <div className="flex items-center gap-2">
                  <input
                    id="custom-buffer-sec"
                    type="number"
                    disabled={!daemonOnline}
                    min={5}
                    max={1200}
                    value={customSecInput}
                    onChange={(e) => setCustomSecInput(e.target.value)}
                    className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono tabular-nums text-[#F4F1EC]"
                  />
                  <button
                    type="button"
                    disabled={!daemonOnline}
                    onClick={handleApplyCustomSeconds}
                    className="h-9 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 border border-white/[0.08] text-xs font-medium text-[#F4F1EC] shrink-0"
                  >
                    Uygula
                  </button>
                </div>
              </div>
            </div>

            {/* Extended buffer + post-trigger tail */}
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-4 pt-4 border-t border-white/[0.08]">
              <div className="space-y-1">
                <label htmlFor="extended-buffer-select" className="block text-xs text-[#A6A19B]">
                  Uzun tampon süresi ({longHotkey})
                </label>
                <select
                  id="extended-buffer-select"
                  disabled={!daemonOnline}
                  value={settings.extendedBufferSec}
                  onChange={(e) =>
                    onUpdateSettings({
                      extendedBufferSec: Math.max(
                        settings.replayBufferSec,
                        Number(e.target.value)
                      ),
                    })
                  }
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono tabular-nums text-[#F4F1EC]"
                >
                  {[30, 60, 120, 180, 300, 600].map((sec) => (
                    <option
                      key={sec}
                      value={sec}
                      disabled={sec < settings.replayBufferSec}
                    >
                      Son {formatBufferDurationLabel(sec)}
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-1">
                <label htmlFor="post-tail-select" className="block text-xs text-[#A6A19B]">
                  Tuşa bastıktan sonraki ek kayıt (kuyruk)
                </label>
                <select
                  id="post-tail-select"
                  disabled={!daemonOnline}
                  value={settings.postTriggerTailSec}
                  onChange={(e) =>
                    onUpdateSettings({ postTriggerTailSec: Number(e.target.value) })
                  }
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono tabular-nums text-[#F4F1EC]"
                >
                  {[0, 2, 4, 6, 10, 15].map((sec) => (
                    <option key={sec} value={sec}>
                      {sec === 0 ? 'Anında kaydet (0 sn)' : `+${sec} saniye bekle`}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            <div className="pt-4 border-t border-white/[0.08] flex flex-col sm:flex-row sm:items-center justify-between gap-4">
              <div className="flex items-center gap-6">
                <div>
                  <div className="text-xs text-[#75706A]">
                    {primaryHotkey} tahmini boyut
                  </div>
                  <div className="text-sm font-medium font-mono tabular-nums text-[#F4F1EC] mt-0.5">
                    ~{primaryClipMB} MB
                  </div>
                </div>
                <div className="h-7 w-px bg-white/[0.08]" />
                <div>
                  <div className="text-xs text-[#75706A]">Üst sınır RAM (tmpfs)</div>
                  <div
                    data-testid="calculated-ram-mb"
                    className="text-sm font-medium font-mono tabular-nums text-[#DE836C] mt-0.5"
                  >
                    {totalRingRamMB} MB
                  </div>
                </div>
              </div>

              <button
                type="button"
                disabled={!isRecording || isSavingClip}
                onClick={() => onQuickSaveBuffer(false)}
                className="h-9 px-4 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 border border-white/[0.12] text-[#F4F1EC] text-xs font-medium transition-colors duration-150 flex items-center justify-center gap-2 whitespace-nowrap shrink-0"
              >
                <span>
                  {isSavingClip
                    ? 'Kaydediliyor...'
                    : `Son ${formatBufferDurationLabel(settings.replayBufferSec, true)} kaydet`}
                </span>
                <kbd className="px-1.5 py-0.5 rounded bg-[#131312] border border-white/[0.1] font-mono text-[11px] text-[#DE836C]">
                  {primaryHotkey}
                </kbd>
              </button>
            </div>
          </section>

          {/* 2. Audio & Microphone Control Panel */}
          <section
            aria-label="Ses ve mikrofon kayıt ayarları"
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 space-y-5"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                {micAudioEnabled ? (
                  <Mic className="w-4 h-4 text-[#DE836C]" strokeWidth={1.6} />
                ) : (
                  <MicOff className="w-4 h-4 text-[#A6A19B]" strokeWidth={1.6} />
                )}
                <h2 className="text-sm font-medium text-[#F4F1EC]">
                  Ses ve mikrofon kontrol paneli
                </h2>
              </div>
              <div className="flex items-center gap-2">
                <span className="text-[11px] font-mono text-[#A6A19B] px-2 py-0.5 rounded bg-[#131312] border border-white/[0.08]">
                  {audioModeSummary}
                </span>
                <button
                  type="button"
                  disabled={!daemonOnline || isRefreshingAudio}
                  onClick={onRefreshAudioNodes}
                  className="h-7 px-2.5 rounded-lg bg-[#131312] hover:bg-[#222120] disabled:opacity-40 border border-white/[0.08] text-xs text-[#A6A19B] hover:text-[#F4F1EC] flex items-center gap-1.5"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${isRefreshingAudio ? 'animate-spin' : ''}`}
                    strokeWidth={1.5}
                  />
                  <span>Cihazları yenile</span>
                </button>
              </div>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
              {/* Desktop / Game Audio Card */}
              <div className="rounded-lg bg-[#131312] border border-white/[0.08] p-4 space-y-3.5">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5 text-xs font-medium text-[#F4F1EC]">
                      <Headphones className="w-3.5 h-3.5 text-[#DE836C] shrink-0" strokeWidth={1.6} />
                      <span>Masaüstü / oyun sesi</span>
                    </div>
                    <p className="text-[11px] text-[#75706A] mt-0.5">
                      Seçili çıkış cihazının monitör sesini kaydeder
                    </p>
                  </div>
                  <button
                    type="button"
                    role="switch"
                    disabled={!daemonOnline}
                    aria-label="Masaüstü ve oyun sesi kaydı"
                    aria-checked={gameAudioEnabled}
                    onClick={() =>
                      onUpdateAudioConfig(
                        { game: !gameAudioEnabled },
                        `Masaüstü sesi ${!gameAudioEnabled ? 'açıldı' : 'kapatıldı'}`
                      )
                    }
                    className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 shrink-0 disabled:opacity-40 ${
                      gameAudioEnabled
                        ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                        : 'bg-[#1A1918] border-white/[0.08] text-[#75706A]'
                    }`}
                  >
                    {gameAudioEnabled ? 'Açık' : 'Kapalı'}
                  </button>
                </div>

                <div className="space-y-1">
                  <label htmlFor="setting-game-device" className="block text-[11px] text-[#A6A19B]">
                    Çıkış kaynağı (PipeWire Sink)
                  </label>
                  <select
                    id="setting-game-device"
                    disabled={!daemonOnline || !gameAudioEnabled}
                    value={gameDevice}
                    onChange={(e) =>
                      onUpdateAudioConfig(
                        { game_device: e.target.value || null },
                        'Masaüstü ses cihazı güncellendi'
                      )
                    }
                    className="w-full h-9 px-3 bg-[#1A1918] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] disabled:opacity-45"
                  >
                    <option value="">Sistem varsayılan çıkışı (otomatik)</option>
                    {outputDevices.map((d) => (
                      <option key={d.node_name} value={d.node_name}>
                        {d.name}
                      </option>
                    ))}
                    {gameDevice &&
                      !outputDevices.some((d) => d.node_name === gameDevice) && (
                        <option value={gameDevice}>{gameDevice} (bağlı değil)</option>
                      )}
                  </select>
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between text-[11px]">
                    <label htmlFor="setting-game-vol" className="text-[#A6A19B]">
                      Masaüstü ses düzeyi
                    </label>
                    <button
                      type="button"
                      disabled={!daemonOnline || !gameAudioEnabled || gameVolDraft === 100}
                      onClick={() => {
                        setGameVolDraft(100);
                        onUpdateAudioConfig({ game_volume_pct: 100 });
                      }}
                      title="100% düzeyine sıfırla"
                      className="font-mono tabular-nums text-[#F4F1EC] hover:text-[#DE836C] disabled:hover:text-[#F4F1EC]"
                    >
                      %{gameVolDraft}
                    </button>
                  </div>
                  <input
                    id="setting-game-vol"
                    type="range"
                    disabled={!daemonOnline || !gameAudioEnabled}
                    min={0}
                    max={200}
                    step={5}
                    value={gameVolDraft}
                    onChange={(e) => setGameVolDraft(Number(e.target.value))}
                    onPointerUp={() => {
                      if (gameVolDraft !== gameVolumePct) {
                        onUpdateAudioConfig({ game_volume_pct: gameVolDraft });
                      }
                    }}
                    onKeyUp={() => {
                      if (gameVolDraft !== gameVolumePct) {
                        onUpdateAudioConfig({ game_volume_pct: gameVolDraft });
                      }
                    }}
                    onBlur={() => {
                      if (gameVolDraft !== gameVolumePct) {
                        onUpdateAudioConfig({ game_volume_pct: gameVolDraft });
                      }
                    }}
                    className="w-full accent-[#C86850] disabled:opacity-45"
                  />
                </div>
              </div>

              {/* Microphone Audio Card */}
              <div className="rounded-lg bg-[#131312] border border-white/[0.08] p-4 space-y-3.5">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5 text-xs font-medium text-[#F4F1EC]">
                      <Mic className="w-3.5 h-3.5 text-[#DE836C] shrink-0" strokeWidth={1.6} />
                      <span>Mikrofon sesi</span>
                    </div>
                    <p className="text-[11px] text-[#75706A] mt-0.5">
                      Sesini klip kaydına canlı olarak dahil eder
                    </p>
                  </div>
                  <button
                    type="button"
                    role="switch"
                    disabled={!daemonOnline}
                    aria-label="Mikrofon kaydı"
                    aria-checked={micAudioEnabled}
                    onClick={() =>
                      onUpdateAudioConfig(
                        { mic: !micAudioEnabled },
                        `Mikrofon kaydı ${!micAudioEnabled ? 'açıldı' : 'kapatıldı'}`
                      )
                    }
                    className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 shrink-0 disabled:opacity-40 ${
                      micAudioEnabled
                        ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                        : 'bg-[#1A1918] border-white/[0.08] text-[#75706A]'
                    }`}
                  >
                    {micAudioEnabled ? 'Açık' : 'Kapalı'}
                  </button>
                </div>

                <div className="space-y-1">
                  <label htmlFor="setting-mic-device" className="block text-[11px] text-[#A6A19B]">
                    Mikrofon cihazı (PipeWire Source)
                  </label>
                  <select
                    id="setting-mic-device"
                    disabled={!daemonOnline || !micAudioEnabled}
                    value={micDevice}
                    onChange={(e) =>
                      onUpdateAudioConfig(
                        { mic_device: e.target.value || null },
                        'Mikrofon cihazı güncellendi'
                      )
                    }
                    className="w-full h-9 px-3 bg-[#1A1918] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] disabled:opacity-45"
                  >
                    <option value="">Sistem varsayılan mikrofonu (otomatik)</option>
                    {inputDevices.map((d) => (
                      <option key={d.node_name} value={d.node_name}>
                        {d.name}
                      </option>
                    ))}
                    {micDevice &&
                      !inputDevices.some((d) => d.node_name === micDevice) && (
                        <option value={micDevice}>{micDevice} (bağlı değil)</option>
                      )}
                  </select>
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between text-[11px]">
                    <label htmlFor="setting-mic-vol" className="text-[#A6A19B]">
                      Mikrofon kazancı
                    </label>
                    <button
                      type="button"
                      disabled={!daemonOnline || !micAudioEnabled || micVolDraft === 100}
                      onClick={() => {
                        setMicVolDraft(100);
                        onUpdateAudioConfig({ mic_volume_pct: 100 });
                      }}
                      title="100% düzeyine sıfırla"
                      className="font-mono tabular-nums text-[#F4F1EC] hover:text-[#DE836C] disabled:hover:text-[#F4F1EC]"
                    >
                      %{micVolDraft}
                    </button>
                  </div>
                  <input
                    id="setting-mic-vol"
                    type="range"
                    disabled={!daemonOnline || !micAudioEnabled}
                    min={0}
                    max={200}
                    step={5}
                    value={micVolDraft}
                    onChange={(e) => setMicVolDraft(Number(e.target.value))}
                    onPointerUp={() => {
                      if (micVolDraft !== micVolumePct) {
                        onUpdateAudioConfig({ mic_volume_pct: micVolDraft });
                      }
                    }}
                    onKeyUp={() => {
                      if (micVolDraft !== micVolumePct) {
                        onUpdateAudioConfig({ mic_volume_pct: micVolDraft });
                      }
                    }}
                    onBlur={() => {
                      if (micVolDraft !== micVolumePct) {
                        onUpdateAudioConfig({ mic_volume_pct: micVolDraft });
                      }
                    }}
                    className="w-full accent-[#C86850] disabled:opacity-45"
                  />
                </div>
              </div>
            </div>

            {/* Option A Track Mixing Mode Selector */}
            <div className="space-y-2 pt-1">
              <div className="flex items-center gap-1.5 text-xs text-[#A6A19B]">
                <Layers className="w-3.5 h-3.5 text-[#DE836C]" strokeWidth={1.6} />
                <span>Klip ses izi kayıt biçimi</span>
              </div>
              <div
                role="group"
                aria-label="Klip ses izi kayıt biçimi"
                className="grid grid-cols-1 sm:grid-cols-2 gap-1 p-1 bg-[#131312] border border-white/[0.08] rounded-lg"
              >
                <button
                  type="button"
                  disabled={!daemonOnline}
                  aria-pressed={!separateTracks}
                  onClick={() =>
                    onUpdateAudioConfig(
                      { separate_tracks: false },
                      'Ses modu: Tek izde canlı miks'
                    )
                  }
                  className={`h-8 px-3 rounded-[6px] text-xs transition-colors duration-150 whitespace-nowrap truncate disabled:opacity-40 ${
                    !separateTracks
                      ? 'surface-active font-medium text-[#F4F1EC]'
                      : 'font-normal text-[#A6A19B] hover:text-[#F4F1EC]'
                  }`}
                >
                  Tek izde birleştir (Önerilen)
                </button>
                <button
                  type="button"
                  disabled={!daemonOnline}
                  aria-pressed={separateTracks}
                  onClick={() =>
                    onUpdateAudioConfig(
                      { separate_tracks: true },
                      'Ses modu: Ayrı ses izleri (çoklu kanal)'
                    )
                  }
                  className={`h-8 px-3 rounded-[6px] text-xs transition-colors duration-150 whitespace-nowrap truncate disabled:opacity-40 ${
                    separateTracks
                      ? 'surface-active font-medium text-[#F4F1EC]'
                      : 'font-normal text-[#A6A19B] hover:text-[#F4F1EC]'
                  }`}
                >
                  Ayrı ses izleri (Çoklu kanal)
                </button>
              </div>
              <p className="text-xs text-[#75706A]">
                {!separateTracks
                  ? 'Masaüstü ve mikrofon sesini tek stereo AAC izinde birleştirir; Blaze Motion, Discord, VLC ve tarayıcılarda her iki ses anında birlikte duyulur.'
                  : 'Kanal 1 masaüstü, Kanal 2 mikrofon olarak ayrı AAC izlerine (-map 0) yazar; kurgu yazılımlarında ayrı kontrol edilir, Discord/Shorts dışa aktarımında otomatik birleştirilir.'}
              </p>
            </div>
          </section>

          {/* 3. Screen & Display Capture Control Panel */}
          <section
            aria-label="Ekran ve görüntü yakalama ayarları"
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 space-y-5"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Monitor className="w-4 h-4 text-[#DE836C]" strokeWidth={1.6} />
                <h2 className="text-sm font-medium text-[#F4F1EC]">
                  Ekran ve görüntü yakalama
                </h2>
              </div>
              <button
                type="button"
                disabled={!daemonOnline || isRefreshingDisplays}
                onClick={onRefreshDisplays}
                className="h-7 px-2.5 rounded-lg bg-[#131312] hover:bg-[#222120] disabled:opacity-40 border border-white/[0.08] text-xs text-[#A6A19B] hover:text-[#F4F1EC] flex items-center gap-1.5"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${isRefreshingDisplays ? 'animate-spin' : ''}`}
                  strokeWidth={1.5}
                />
                <span>Monitörleri tara</span>
              </button>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-12 gap-4 items-end">
              <div className="sm:col-span-6 space-y-1">
                <label htmlFor="setting-display-monitor" className="block text-xs text-[#A6A19B]">
                  Kayıt monitörü (Wayland / DRM)
                </label>
                <select
                  id="setting-display-monitor"
                  disabled={!daemonOnline}
                  value={displayMonitor}
                  onChange={(e) =>
                    onUpdateDisplayConfig(
                      { monitor: e.target.value || null },
                      'Kayıt monitörü güncellendi'
                    )
                  }
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono text-[#F4F1EC]"
                >
                  <option value="">Otomatik (aktif GPU birincil ekranı)</option>
                  {displays.map((d) => (
                    <option key={`${d.gpu_id}-${d.connector}`} value={d.connector}>
                      {d.connector}
                      {d.resolution ? ` · ${d.resolution}` : ''} ({d.gpu_id})
                    </option>
                  ))}
                  {displayMonitor &&
                    !displays.some((d) => d.connector === displayMonitor) && (
                      <option value={displayMonitor}>
                        {displayMonitor} (bağlı değil)
                      </option>
                    )}
                </select>
              </div>

              <div className="sm:col-span-6 space-y-1">
                <span className="block text-xs text-[#A6A19B]">
                  Çıkış çözünürlüğü (VA-API ölçekleme)
                </span>
                <div
                  role="group"
                  aria-label="Çıkış çözünürlüğü"
                  className="grid grid-cols-4 gap-1 p-1 bg-[#131312] border border-white/[0.08] rounded-lg h-9"
                >
                  {RESOLUTION_OPTIONS.map((opt) => (
                    <button
                      key={opt.id}
                      type="button"
                      disabled={!daemonOnline}
                      aria-pressed={displayResolution === opt.id}
                      onClick={() =>
                        onUpdateDisplayConfig(
                          { resolution: opt.id },
                          `Çıkış çözünürlüğü: ${opt.label}`
                        )
                      }
                      className={`rounded-[5px] text-xs font-mono transition-colors duration-150 disabled:opacity-40 ${
                        displayResolution === opt.id
                          ? 'surface-active font-medium text-[#F4F1EC]'
                          : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                      }`}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>
              </div>
            </div>

            <div className="flex items-center justify-between gap-3 pt-4 border-t border-white/[0.08]">
              <div className="min-w-0">
                <div className="flex items-center gap-1.5 text-xs font-medium text-[#F4F1EC]">
                  <MousePointer className="w-3.5 h-3.5 text-[#DE836C] shrink-0" strokeWidth={1.6} />
                  <span>Fare imlecini kayda dahil et</span>
                </div>
                <p className="text-[11px] text-[#75706A] mt-0.5">
                  Kapalıyken ScreenCast imleç katmanı gizlenir (sinematik / temiz oyun kaydı).
                </p>
              </div>
              <button
                type="button"
                role="switch"
                disabled={!daemonOnline}
                aria-label="Fare imlecini kayda dahil et"
                aria-checked={showCursor}
                onClick={() =>
                  onUpdateDisplayConfig(
                    { show_cursor: !showCursor },
                    `Fare imleci ${!showCursor ? 'gösterilecek' : 'gizlenecek'}`
                  )
                }
                className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 whitespace-nowrap shrink-0 disabled:opacity-40 ${
                  showCursor
                    ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                    : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                }`}
              >
                {showCursor ? 'Açık' : 'Kapalı'}
              </button>
            </div>
          </section>

          {/* 4. Real Auto/Manual GPU Selection, Encoder & Storage */}
          <section
            aria-label="GPU seçimi, kodlayıcı ve depolama"
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 space-y-5"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Cpu className="w-4 h-4 text-[#DE836C]" strokeWidth={1.5} />
                <h2 className="text-sm font-medium text-[#F4F1EC]">
                  GPU ve donanım kodlayıcı
                </h2>
              </div>
              <button
                type="button"
                disabled={!daemonOnline || isInGame || isProbingGpus}
                onClick={onRefreshGpus}
                className="h-7 px-2.5 rounded-lg bg-[#131312] hover:bg-[#222120] disabled:opacity-40 border border-white/[0.08] text-xs text-[#A6A19B] hover:text-[#F4F1EC] flex items-center gap-1.5"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${isProbingGpus ? 'animate-spin' : ''}`}
                  strokeWidth={1.5}
                />
                <span>{isInGame ? 'Oyunda kilitli' : 'GPU tara'}</span>
              </button>
            </div>

            {gpuReport && (
              <div className="rounded-lg bg-[#131312] border border-white/[0.08] p-3.5 space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                  <span className="text-[#F4F1EC] font-medium">
                    Seçili:{' '}
                    <span className="font-mono text-[#DE836C]">
                      {gpuReport.selection.cap
                        ? `${gpuReport.selection.cap.codec}_${gpuReport.selection.cap.backend}`
                        : 'Yazılım yedeği'}
                    </span>{' '}
                    {gpuReport.selection.gpu_id ? `(${gpuReport.selection.gpu_id})` : ''}
                  </span>
                  <span className="font-mono text-[11px] text-[#75706A]">
                    {gpuReport.context.laptop ? 'Dizüstü' : 'Masaüstü'} ·{' '}
                    {gpuReport.context.on_battery ? 'Pilde' : 'AC güç'} ·{' '}
                    {gpuReport.selection.zero_copy ? 'Sıfır kopya' : 'Kopyalı'}
                  </span>
                </div>
                <div className="text-xs text-[#A6A19B]">
                  Gerekçe: {gpuReport.selection.reason}
                </div>
                <div className="divide-y divide-white/[0.06] pt-1">
                  {gpuReport.gpus.map((c) => (
                    <div
                      key={c.gpu.id}
                      className="py-1.5 flex flex-wrap items-center justify-between gap-2 text-xs font-mono"
                    >
                      <span className="text-[#F4F1EC]">
                        {c.gpu.id} · {c.gpu.vendor} ({c.gpu.driver})
                        {c.gpu.drives_display ? ' · ekran' : ''}
                      </span>
                      <span className="text-[#75706A]">
                        {c.caps.length > 0
                          ? c.caps.map((k) => `${k.backend}/${k.codec}`).join(', ')
                          : c.probed
                          ? 'kodlayıcı yok'
                          : 'pilde uyutuldu'}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            )}

            <div className="grid grid-cols-1 sm:grid-cols-3 gap-4">
              <div className="space-y-1">
                <label htmlFor="setting-gpu-mode" className="block text-xs text-[#A6A19B]">
                  GPU seçim modu
                </label>
                <select
                  id="setting-gpu-mode"
                  disabled={!daemonOnline}
                  value={gpuMode}
                  onChange={(e) => {
                    const nextMode = e.target.value as DaemonGpuMode;
                    const firstId =
                      gpuDevice || gpuReport?.gpus[0]?.gpu.id || null;
                    onUpdateDaemonConfig({
                      gpu: {
                        mode: nextMode,
                        device: nextMode === 'manual' ? firstId : null,
                        codec: gpuCodec,
                      },
                    });
                  }}
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC]"
                >
                  <option value="auto">Otomatik (önerilen)</option>
                  <option value="manual">Manuel seçim</option>
                </select>
              </div>

              <div className="space-y-1">
                <label htmlFor="setting-gpu-device" className="block text-xs text-[#A6A19B]">
                  Manuel GPU (PCI)
                </label>
                <select
                  id="setting-gpu-device"
                  disabled={!daemonOnline || gpuMode !== 'manual'}
                  value={gpuDevice}
                  onChange={(e) =>
                    onUpdateDaemonConfig({
                      gpu: { mode: 'manual', device: e.target.value || null, codec: gpuCodec },
                    })
                  }
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono text-[#F4F1EC] disabled:opacity-45"
                >
                  {(gpuReport?.gpus ?? []).map((c) => (
                    <option key={c.gpu.id} value={c.gpu.id}>
                      {c.gpu.id} ({c.gpu.vendor})
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-1">
                <label htmlFor="setting-gpu-codec" className="block text-xs text-[#A6A19B]">
                  Codec tercihi
                </label>
                <select
                  id="setting-gpu-codec"
                  disabled={!daemonOnline}
                  value={gpuCodec}
                  onChange={(e) =>
                    onUpdateDaemonConfig({
                      gpu: {
                        mode: gpuMode,
                        device: gpuMode === 'manual' ? gpuDevice || null : null,
                        codec: e.target.value as DaemonCodecPref,
                      },
                    })
                  }
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono text-[#F4F1EC]"
                >
                  <option value="auto">Otomatik (HEVC → H.264)</option>
                  <option value="hevc">HEVC (H.265)</option>
                  <option value="h264">H.264</option>
                  <option value="av1">AV1</option>
                </select>
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-12 gap-4 items-center pt-4 border-t border-white/[0.08]">
              <div className="sm:col-span-5 space-y-1">
                <span className="block text-xs text-[#A6A19B]">Kare hızı (FPS)</span>
                <div
                  role="group"
                  aria-label="Kayıt kare hızı"
                  className="grid grid-cols-4 gap-1 p-1 bg-[#131312] border border-white/[0.08] rounded-lg h-9"
                >
                  {([30, 60, 120, 144] as const).map((fpsVal) => (
                    <button
                      key={fpsVal}
                      type="button"
                      disabled={!daemonOnline}
                      onClick={() => onUpdateSettings({ fps: fpsVal })}
                      aria-pressed={settings.fps === fpsVal}
                      className={`rounded-[5px] text-xs font-mono tabular-nums transition-colors duration-150 disabled:opacity-40 ${
                        settings.fps === fpsVal
                          ? 'surface-active font-medium text-[#F4F1EC]'
                          : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                      }`}
                    >
                      {fpsVal}
                    </button>
                  ))}
                </div>
              </div>

              <div className="sm:col-span-7 space-y-2">
                <div className="flex justify-between text-xs">
                  <label htmlFor="bitrate-slider" className="text-[#A6A19B]">
                    Hedef bit hızı
                  </label>
                  <span className="font-mono tabular-nums font-medium text-[#F4F1EC]">
                    {bitrateDraft} Mbps
                  </span>
                </div>
                <input
                  id="bitrate-slider"
                  type="range"
                  disabled={!daemonOnline}
                  min={6}
                  max={80}
                  step={2}
                  value={bitrateDraft}
                  onChange={(e) => setBitrateDraft(Number(e.target.value))}
                  onPointerUp={() => {
                    if (bitrateDraft !== settings.bitrateMbps) {
                      onUpdateSettings({ bitrateMbps: bitrateDraft });
                    }
                  }}
                  onKeyUp={() => {
                    if (bitrateDraft !== settings.bitrateMbps) {
                      onUpdateSettings({ bitrateMbps: bitrateDraft });
                    }
                  }}
                  className="w-full accent-[#C86850]"
                />
              </div>
            </div>

            {/* Storage Directory & Quota */}
            <div className="pt-4 border-t border-white/[0.08] grid grid-cols-1 sm:grid-cols-12 gap-4 items-end">
              <div className="sm:col-span-6 space-y-1">
                <label htmlFor="setting-storage-dir" className="block text-xs text-[#A6A19B]">
                  Kayıt dizini
                </label>
                <div className="flex gap-2">
                  <input
                    id="setting-storage-dir"
                    type="text"
                    disabled={!daemonOnline}
                    value={storageDirDraft}
                    onChange={(e) => setStorageDirDraft(e.target.value)}
                    className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono text-[#F4F1EC]"
                  />
                  <button
                    type="button"
                    disabled={!daemonOnline || storageDirDraft === settings.storageDirectory}
                    onClick={() =>
                      onUpdateSettings({ storageDirectory: storageDirDraft.trim() })
                    }
                    className="h-9 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 border border-white/[0.08] text-xs font-medium text-[#F4F1EC] shrink-0"
                  >
                    Kaydet
                  </button>
                </div>
              </div>

              <div className="sm:col-span-3 space-y-1">
                <label htmlFor="setting-quota-gb" className="block text-xs text-[#A6A19B]">
                  Kota (GB, 0=sınırsız)
                </label>
                <input
                  id="setting-quota-gb"
                  type="number"
                  disabled={!daemonOnline}
                  min={0}
                  max={10000}
                  value={quotaDraft}
                  onChange={(e) => setQuotaDraft(e.target.value)}
                  onBlur={() => {
                    const parsed = Math.max(0, Math.min(10000, Math.round(Number(quotaDraft) || 0)));
                    setQuotaDraft(String(parsed));
                    if (parsed !== settings.maxStorageQuotaGB) {
                      onUpdateSettings({ maxStorageQuotaGB: parsed });
                    }
                  }}
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono text-[#F4F1EC]"
                />
              </div>

              <div className="sm:col-span-3 flex items-center justify-between gap-2 h-9">
                <span className="text-xs text-[#A6A19B]">Eskileri sil</span>
                <button
                  type="button"
                  role="switch"
                  disabled={!daemonOnline}
                  aria-label="Kota dolduğunda eski klipleri otomatik sil"
                  aria-checked={settings.autoDeleteOldest}
                  onClick={() =>
                    onUpdateSettings({ autoDeleteOldest: !settings.autoDeleteOldest })
                  }
                  className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 whitespace-nowrap shrink-0 disabled:opacity-40 ${
                    settings.autoDeleteOldest
                      ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                      : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                  }`}
                >
                  {settings.autoDeleteOldest ? 'Açık' : 'Kapalı'}
                </button>
              </div>
            </div>

            {/* Background Lifecycle & Audio Feedback Controls */}
            <div className="pt-4 border-t border-white/[0.08] space-y-3">
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5 text-xs font-medium text-[#F4F1EC]">
                    <Power className="w-3.5 h-3.5 text-[#DE836C] shrink-0" strokeWidth={1.6} />
                    <span>Pencere kapanınca tam kapat</span>
                  </div>
                  <p className="text-[11px] text-[#75706A] mt-0.5">
                    Açıkken Blaze Motion penceresi kapatıldığında ekran/mikrofon yakalama ve arka plan servisi tamamen durdurulur (eski bilgisayarlarda sıfır yük).
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  disabled={!daemonOnline}
                  aria-label="Pencere kapanınca yakalama ve arka plan servisini tamamen kapat"
                  aria-checked={settings.stopOnWindowClose}
                  onClick={() =>
                    onUpdateSettings({ stopOnWindowClose: !settings.stopOnWindowClose })
                  }
                  className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 whitespace-nowrap shrink-0 disabled:opacity-40 ${
                    settings.stopOnWindowClose
                      ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                      : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                  }`}
                >
                  {settings.stopOnWindowClose ? 'Açık' : 'Arka Planda Tut'}
                </button>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-3 pt-2 border-t border-white/[0.05]">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5 text-xs font-medium text-[#F4F1EC]">
                    <Volume2 className="w-3.5 h-3.5 text-[#DE836C] shrink-0" strokeWidth={1.6} />
                    <span>Klip kayıt ses efekti</span>
                  </div>
                  <p className="text-[11px] text-[#75706A] mt-0.5">
                    Kısayola basıldığında klibin başarıyla kaydedildiğini kristal ses efektiyle bildirir.
                  </p>
                </div>
                <div className="flex items-center gap-2 shrink-0">
                  <button
                    type="button"
                    disabled={!daemonOnline}
                    onClick={onTestSoundCue}
                    className="h-8 px-2.5 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 border border-white/[0.08] text-xs font-medium text-[#F4F1EC] whitespace-nowrap"
                  >
                    Test Sesi Çal
                  </button>
                  <button
                    type="button"
                    role="switch"
                    disabled={!daemonOnline}
                    aria-label="Klip kaydedildiğinde ses efekti çal"
                    aria-checked={settings.osdSoundCue}
                    onClick={() =>
                      onUpdateSettings({ osdSoundCue: !settings.osdSoundCue })
                    }
                    className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 whitespace-nowrap disabled:opacity-40 ${
                      settings.osdSoundCue
                        ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                        : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                    }`}
                  >
                    {settings.osdSoundCue ? 'Açık' : 'Kapalı'}
                  </button>
                </div>
              </div>

              <div className="flex items-center justify-between gap-3 pt-2 border-t border-white/[0.05]">
                <div className="min-w-0">
                  <div className="text-xs font-medium text-[#F4F1EC]">
                    Masaüstü bildirim onayı (OSD)
                  </div>
                  <p className="text-[11px] text-[#75706A] mt-0.5">
                    Klip kaydedildiğinde SolarUI bildirim alanında kısa onay gösterir.
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  disabled={!daemonOnline}
                  aria-label="Klip kaydedildiğinde masaüstü bildirimi göster"
                  aria-checked={settings.osdEnabled}
                  onClick={() =>
                    onUpdateSettings({ osdEnabled: !settings.osdEnabled })
                  }
                  className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 whitespace-nowrap shrink-0 disabled:opacity-40 ${
                    settings.osdEnabled
                      ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                      : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                  }`}
                >
                  {settings.osdEnabled ? 'Açık' : 'Kapalı'}
                </button>
              </div>
            </div>
          </section>
        </div>

        {/* RIGHT 5 COLUMNS: Niri Global Hotkeys + Recent Captures */}
        <div className="lg:col-span-5 space-y-6">
          <section
            aria-label="Global klavye kısayolları"
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl overflow-hidden"
          >
            <div className="px-5 py-4 border-b border-white/[0.08] space-y-2">
              <div className="flex items-center justify-between gap-2">
                <h2 className="text-sm font-medium text-[#F4F1EC]">
                  Global kısayollar (Niri)
                </h2>
                <button
                  type="button"
                  disabled={!daemonOnline}
                  onClick={onInstallNiriBinds}
                  className="h-7 px-2.5 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 border border-white/[0.1] text-xs font-medium text-[#DE836C] flex items-center gap-1.5"
                >
                  <Download className="w-3.5 h-3.5" strokeWidth={1.5} />
                  <span>Niri&apos;ye yaz</span>
                </button>
              </div>
              <p className="text-xs text-[#A6A19B]">
                Tam ekran oyunlar dahil her yerde çalışır (allow-inhibiting=false · blaze-motion.kdl)
              </p>
            </div>

            {conflictWarning && (
              <div
                role="alert"
                className="mx-5 mt-3 p-3 rounded-lg bg-[#361D1A] border border-[#C75C52]/50 text-xs text-[#F4D9D6]"
              >
                {conflictWarning}
              </div>
            )}

            <div className="divide-y divide-white/[0.06]">
              {settings.hotkeys.map((hk) => {
                const isListening = listeningHotkeyId === hk.id;
                const dynamicWindow =
                  hk.id === 'save-clip'
                    ? `Son ${formatBufferDurationLabel(settings.replayBufferSec, true)}`
                    : hk.id === 'save-long-clip'
                    ? `Son ${formatBufferDurationLabel(settings.extendedBufferSec, true)}`
                    : null;

                return (
                  <div
                    key={hk.id}
                    className="px-5 py-3.5 flex items-center justify-between gap-4 hover:bg-[#201F1E] transition-colors duration-150"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="text-[13px] font-medium text-[#F4F1EC]">
                          {hk.label}
                        </span>
                        {dynamicWindow && (
                          <span className="text-xs font-mono tabular-nums text-[#75706A]">
                            · {dynamicWindow}
                          </span>
                        )}
                      </div>
                      <div className="text-xs text-[#75706A] mt-0.5">
                        {hk.description}
                      </div>
                    </div>

                    <button
                      type="button"
                      disabled={!daemonOnline}
                      onClick={() => {
                        setConflictWarning(null);
                        setListeningHotkeyId(isListening ? null : hk.id);
                      }}
                      aria-label={`${hk.label} kısayolunu değiştir, mevcut: ${hk.combo}`}
                      className={`h-7 px-2.5 rounded-[6px] font-mono text-xs font-medium whitespace-nowrap shrink-0 transition-colors duration-150 disabled:opacity-40 ${
                        isListening
                          ? 'bg-[#C86850] text-[#131312] border border-[#DE836C]'
                          : 'keycap text-[#F4F1EC] hover:text-[#DE836C]'
                      }`}
                    >
                      {isListening ? 'Tuş bekleniyor' : hk.combo}
                    </button>
                  </div>
                );
              })}
            </div>
          </section>

          {/* Recent Real Captures */}
          <section
            aria-label="Son yakalanan kayıtlar özeti"
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl overflow-hidden"
          >
            <div className="px-5 py-4 border-b border-white/[0.08] flex items-center justify-between gap-2">
              <div>
                <h2 className="text-sm font-medium text-[#F4F1EC]">
                  Son yakalananlar
                </h2>
                <p className="text-xs text-[#75706A] mt-0.5 font-mono truncate max-w-[260px]">
                  {settings.storageDirectory}
                </p>
              </div>
              <button
                type="button"
                onClick={onOpenGallery}
                className="text-xs text-[#DE836C] hover:text-[#F4F1EC] font-medium flex items-center gap-1 whitespace-nowrap shrink-0"
              >
                <span>Tüm galeri</span>
                <ArrowRight className="w-3.5 h-3.5" strokeWidth={1.5} />
              </button>
            </div>

            {recentClips.length === 0 ? (
              <div className="p-6 text-xs text-[#75706A] text-center">
                Henüz kaydedilmiş klip yok. Kısayola basarak veya yukarıdaki Kliple düğmesiyle ilk klibinizi alın.
              </div>
            ) : (
              <div className="divide-y divide-white/[0.06]">
                {recentClips.slice(0, 5).map((clip) => (
                  <div
                    key={clip.id}
                    className="px-5 py-3 flex items-center justify-between gap-3 hover:bg-[#201F1E] transition-colors duration-150"
                  >
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium text-[#F4F1EC] truncate">
                        {clip.title}
                      </div>
                      <div className="text-xs text-[#75706A] font-mono tabular-nums mt-0.5">
                        {clip.game} · {formatTimecode(clip.durationSec)} · {clip.sizeMB} MB
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => onOpenClipInEditor(clip.id)}
                      className="h-7 px-2.5 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs text-[#F4F1EC] shrink-0"
                    >
                      Aç
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
      </div>
    </div>
  );
};
