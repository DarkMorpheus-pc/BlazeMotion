/**
 * @license
 * SPDX-License-Identifier: Apache-2.0
 */

import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { AlertTriangle, X } from 'lucide-react';
import {
  DaemonAudioConfig,
  DaemonAudioNode,
  DaemonConfig,
  DaemonDisplayConfig,
  DaemonDisplayOutput,
  DaemonEvent,
  DaemonExportResult,
  DaemonGameProfile,
  DaemonGpuReport,
  DaemonOfflineError,
  DaemonStatus,
  daemonAudioNodesToUi,
  daemonClient,
  daemonClipToUi,
  daemonConfigToSettings,
} from './api/daemonClient';
import { AudioMixerView } from './components/AudioMixerView';
import { AutoCaptureView } from './components/AutoCaptureView';
import { EditorView } from './components/EditorView';
import { ExportModal } from './components/ExportModal';
import { LibraryView } from './components/LibraryView';
import { SettingsView } from './components/SettingsView';
import { Sidebar } from './components/Sidebar';
import { TopBar } from './components/TopBar';
import { TrendingGamesView } from './components/TrendingGamesView';
import { INITIAL_SETTINGS } from './data/initialData';
import {
  ActiveSection,
  AutoCaptureProfile,
  ExportPreset,
  GameClip,
  HotkeyBinding,
  LibraryFilterState,
  PipeWireAppNode,
  PostGameSyncState,
  RecorderSettings,
  SteamGameItem,
} from './types/clip';
import { filterAndSortClips } from './utils/clipLogic';
import {
  detectPlayedGamesFromClips,
  inferCategoryForGame,
} from './utils/recommendationLogic';

export default function App() {
  const [activeSection, setActiveSection] = useState<ActiveSection>(
    ActiveSection.HomeRecorder
  );

  const [daemonOnline, setDaemonOnline] = useState<boolean>(false);
  const [daemonStatus, setDaemonStatus] = useState<DaemonStatus | null>(null);
  const [daemonConfig, setDaemonConfig] = useState<DaemonConfig | null>(null);
  const [daemonConfigToml, setDaemonConfigToml] = useState<{
    toml: string;
    path: string;
  } | null>(null);
  const [gpuReport, setGpuReport] = useState<DaemonGpuReport | null>(null);

  const [clips, setClips] = useState<GameClip[]>([]);
  const [folders, setFolders] = useState<string[]>(['Genel kayıtlar']);
  const [rawAudioNodes, setRawAudioNodes] = useState<DaemonAudioNode[]>([]);
  const [pipewireNodes, setPipewireNodes] = useState<PipeWireAppNode[]>([]);
  const [displays, setDisplays] = useState<DaemonDisplayOutput[]>([]);

  const [isSavingClip, setIsSavingClip] = useState(false);
  const [isProbingGpus, setIsProbingGpus] = useState(false);
  const [isRefreshingAudio, setIsRefreshingAudio] = useState(false);
  const [isRefreshingDisplays, setIsRefreshingDisplays] = useState(false);

  const [selectedEditorClipId, setSelectedEditorClipId] = useState<string>('');
  const [exportingClip, setExportingClip] = useState<GameClip | null>(null);

  const [filter, setFilter] = useState<LibraryFilterState>({
    query: '',
    game: 'Tümü',
    status: 'all',
    folder: 'Tümü',
    sortBy: 'newest',
  });

  const [syncGeneration, setSyncGeneration] = useState<number>(0);
  const [lastSyncedGame, setLastSyncedGame] = useState<string>('Forza Horizon 4');
  const [lastSyncedAtLabel, setLastSyncedAtLabel] = useState<string>(
    'Oyun çıkışında otomatik eşitlenir'
  );

  const [osdToast, setOsdToast] = useState<{
    title: string;
    detail: string;
  } | null>(null);

  const showToast = useCallback((title: string, detail: string) => {
    setOsdToast({ title, detail });
  }, []);

  useEffect(() => {
    if (!osdToast) return;
    const t = window.setTimeout(() => setOsdToast(null), 4000);
    return () => window.clearTimeout(t);
  }, [osdToast]);

  const settings: RecorderSettings = useMemo(() => {
    if (!daemonConfig) return INITIAL_SETTINGS;
    return daemonConfigToSettings(
      daemonConfig,
      daemonStatus?.clips_dir ?? '~/Videos/BlazeMotion'
    );
  }, [daemonConfig, daemonStatus?.clips_dir]);

  const refreshLibrary = useCallback(async () => {
    try {
      const lib = await daemonClient.listClips();
      const mapped = lib.clips.map(daemonClipToUi);
      setClips(mapped);
      setFolders(lib.folders.length > 0 ? lib.folders : ['Genel kayıtlar']);
      setSelectedEditorClipId((prev) =>
        mapped.some((c) => c.id === prev) ? prev : mapped[0]?.id ?? ''
      );
    } catch {
      // ignore if offline
    }
  }, []);

  const refreshStatus = useCallback(async () => {
    try {
      const st = await daemonClient.getStatus();
      setDaemonStatus(st);
      setDaemonOnline(true);
      if (st.pending_sync && !st.in_game) {
        setLastSyncedGame(st.pending_sync.game);
        setLastSyncedAtLabel('Oyun çıkışında eşitlendi');
        setSyncGeneration((g) => g + 1);
        daemonClient.ackSync().catch(() => {});
      }
    } catch (err) {
      if (err instanceof DaemonOfflineError) {
        setDaemonOnline(false);
      }
    }
  }, []);

  const refreshConfig = useCallback(async () => {
    try {
      const [cfg, toml] = await Promise.all([
        daemonClient.getConfig(),
        daemonClient.getConfigToml(),
      ]);
      setDaemonConfig(cfg);
      setDaemonConfigToml(toml);
    } catch {
      // ignore if offline
    }
  }, []);

  const refreshAudioNodes = useCallback(async () => {
    setIsRefreshingAudio(true);
    try {
      const res = await daemonClient.listAudioNodes();
      setRawAudioNodes(res.nodes);
      setPipewireNodes(daemonAudioNodesToUi(res.nodes));
    } catch (err) {
      showToast('PipeWire düğümleri okunamadı', String((err as Error)?.message ?? err));
    } finally {
      setIsRefreshingAudio(false);
    }
  }, [showToast]);

  const refreshDisplays = useCallback(async () => {
    setIsRefreshingDisplays(true);
    try {
      const res = await daemonClient.listDisplays();
      setDisplays(res.displays);
    } catch (err) {
      showToast('Ekran listesi okunamadı', String((err as Error)?.message ?? err));
    } finally {
      setIsRefreshingDisplays(false);
    }
  }, [showToast]);

  const bootstrapFromDaemon = useCallback(async () => {
    try {
      const [st, cfg, toml, lib, gpus, audioRes, dispRes] = await Promise.all([
        daemonClient.getStatus(),
        daemonClient.getConfig(),
        daemonClient.getConfigToml(),
        daemonClient.listClips(),
        daemonClient.getGpus(false),
        daemonClient.listAudioNodes().catch(() => ({ nodes: [] as DaemonAudioNode[] })),
        daemonClient.listDisplays().catch(() => ({ displays: [] as DaemonDisplayOutput[] })),
      ]);
      setDaemonOnline(true);
      setDaemonStatus(st);
      setDaemonConfig(cfg);
      setDaemonConfigToml(toml);
      setGpuReport(gpus);
      setRawAudioNodes(audioRes.nodes);
      setPipewireNodes(daemonAudioNodesToUi(audioRes.nodes));
      setDisplays(dispRes.displays);
      const mapped = lib.clips.map(daemonClipToUi);
      setClips(mapped);
      setFolders(lib.folders.length > 0 ? lib.folders : ['Genel kayıtlar']);
      setSelectedEditorClipId((prev) =>
        mapped.some((c) => c.id === prev) ? prev : mapped[0]?.id ?? ''
      );
      if (st.pending_sync && !st.in_game) {
        setLastSyncedGame(st.pending_sync.game);
        setLastSyncedAtLabel('Oyun çıkışında eşitlendi');
        setSyncGeneration((g) => g + 1);
        daemonClient.ackSync().catch(() => {});
      } else if (mapped[0]?.game && mapped[0].game !== 'Masaüstü') {
        setLastSyncedGame(mapped[0].game);
      }
    } catch (err) {
      if (err instanceof DaemonOfflineError) {
        setDaemonOnline(false);
      }
    }
  }, []);

  // Initial load + real SSE subscription to blaze-motiond
  useEffect(() => {
    bootstrapFromDaemon();
    const unsub = daemonClient.subscribeEvents(
      (ev: DaemonEvent) => {
        if (ev.type === 'game_started') {
          refreshStatus();
          showToast(
            'Oyun algılandı (Niri)',
            `${ev.game.name} açıkken arka plan ağ senkronizasyonu kilitlendi`
          );
        } else if (ev.type === 'game_exited') {
          setLastSyncedGame(ev.game.name);
          setLastSyncedAtLabel('Az önce (oyun çıkışı)');
          setSyncGeneration((g) => g + 1);
          daemonClient.ackSync().catch(() => {});
          refreshStatus();
          showToast(
            'Oyundan çıkıldı · Öneriler yenilendi',
            `${ev.game.name} (${ev.category}) kategorisine göre Trendler güncelleniyor`
          );
        } else if (
          ev.type === 'clip_saved' ||
          ev.type === 'clip_updated' ||
          ev.type === 'clip_deleted'
        ) {
          refreshLibrary();
          refreshStatus();
        } else if (ev.type === 'config_updated') {
          refreshConfig();
          refreshStatus();
        }
      },
      (online) => {
        setDaemonOnline(online);
        if (online) {
          bootstrapFromDaemon();
        }
      }
    );
    return unsub;
  }, [bootstrapFromDaemon, refreshConfig, refreshLibrary, refreshStatus, showToast]);

  // Lightweight 2s ring fill refresh ONLY while the UI window is visible & daemon is online
  useEffect(() => {
    if (!daemonOnline) return;
    const t = window.setInterval(() => {
      if (document.visibilityState === 'visible') {
        refreshStatus();
      }
    }, 2000);
    return () => window.clearInterval(t);
  }, [daemonOnline, refreshStatus]);

  // Load real PipeWire audio nodes on demand when entering AudioMixer
  useEffect(() => {
    if (activeSection === ActiveSection.AudioMixer && daemonOnline) {
      refreshAudioNodes();
    }
  }, [activeSection, daemonOnline, refreshAudioNodes]);

  const saveDaemonConfig = useCallback(
    async (next: DaemonConfig, toastTitle?: string) => {
      try {
        const saved = await daemonClient.setConfig(next);
        setDaemonConfig(saved);
        const [toml, gpus] = await Promise.all([
          daemonClient.getConfigToml(),
          daemonClient.getGpus(false).catch(() => null),
        ]);
        setDaemonConfigToml(toml);
        if (gpus) setGpuReport(gpus);
        await refreshStatus();
        if (toastTitle) {
          showToast(toastTitle, 'config.toml diske yazıldı ve canlı uygulandı');
        }
        return { ok: true as const };
      } catch (err) {
        const msg = String((err as Error)?.message ?? err);
        showToast('Ayar kaydedilemedi', msg);
        return { ok: false as const, error: msg };
      }
    },
    [refreshStatus, showToast]
  );

  const handleUpdateDaemonConfig = useCallback(
    (patch: Partial<DaemonConfig>) => {
      if (!daemonConfig) return;
      saveDaemonConfig({ ...daemonConfig, ...patch });
    },
    [daemonConfig, saveDaemonConfig]
  );

  const handleUpdateSettings = useCallback(
    (patch: Partial<RecorderSettings>) => {
      if (!daemonConfig) return;
      const next: DaemonConfig = {
        ...daemonConfig,
        replay_buffer_sec: patch.replayBufferSec ?? daemonConfig.replay_buffer_sec,
        extended_buffer_sec:
          patch.extendedBufferSec ?? daemonConfig.extended_buffer_sec,
        post_trigger_tail_sec:
          patch.postTriggerTailSec ?? daemonConfig.post_trigger_tail_sec,
        bitrate_kbps:
          patch.bitrateMbps !== undefined
            ? patch.bitrateMbps * 1000
            : daemonConfig.bitrate_kbps,
        fps: patch.fps ?? daemonConfig.fps,
        clips_dir:
          patch.storageDirectory !== undefined
            ? patch.storageDirectory || null
            : daemonConfig.clips_dir,
        max_storage_gb:
          patch.maxStorageQuotaGB ?? daemonConfig.max_storage_gb,
        auto_delete_oldest:
          patch.autoDeleteOldest ?? daemonConfig.auto_delete_oldest,
        osd_enabled: patch.osdEnabled ?? daemonConfig.osd_enabled,
        osd_corner: patch.osdCorner ?? daemonConfig.osd_corner,
        osd_sound_cue: patch.osdSoundCue ?? daemonConfig.osd_sound_cue,
        stop_on_window_close:
          patch.stopOnWindowClose ?? daemonConfig.stop_on_window_close ?? true,
      };
      saveDaemonConfig(next);
    },
    [daemonConfig, saveDaemonConfig]
  );

  const handleUpdateHotkey = useCallback(
    (id: HotkeyBinding['id'], newCombo: string) => {
      if (!daemonConfig) return;
      if (id !== 'save-clip' && id !== 'save-long-clip' && id !== 'add-bookmark') {
        return;
      }
      const nextHotkeys = daemonConfig.hotkeys.some((h) => h.action === id)
        ? daemonConfig.hotkeys.map((h) =>
            h.action === id ? { ...h, combo: newCombo } : h
          )
        : [...daemonConfig.hotkeys, { action: id, combo: newCombo }];
      saveDaemonConfig(
        { ...daemonConfig, hotkeys: nextHotkeys },
        `Kısayol güncellendi (${newCombo})`
      );
    },
    [daemonConfig, saveDaemonConfig]
  );

  const handleInstallNiriBinds = useCallback(async () => {
    try {
      const res = await daemonClient.installBinds();
      showToast('Niri kısayolları yazıldı', res.path);
    } catch (err) {
      showToast('Niri kısayolları yazılamadı', String((err as Error)?.message ?? err));
    }
  }, [showToast]);

  const handleRefreshGpus = useCallback(async () => {
    setIsProbingGpus(true);
    try {
      const report = await daemonClient.getGpus(true);
      setGpuReport(report);
      await refreshStatus();
      showToast('GPU taraması tamamlandı', report.selection.reason);
    } catch (err) {
      showToast('GPU taranamadı', String((err as Error)?.message ?? err));
    } finally {
      setIsProbingGpus(false);
    }
  }, [refreshStatus, showToast]);

  const handleQuickSaveBuffer = useCallback(
    async (long = false) => {
      setIsSavingClip(true);
      try {
        const saved = await daemonClient.saveClip(long);
        await refreshLibrary();
        await refreshStatus();
        setSelectedEditorClipId(saved.id);
        showToast(
          `Klip kaydedildi (${saved.duration_secs} sn)`,
          saved.path
        );
      } catch (err) {
        showToast('Klip kaydedilemedi', String((err as Error)?.message ?? err));
      } finally {
        setIsSavingClip(false);
      }
    },
    [refreshLibrary, refreshStatus, showToast]
  );

  const handleTestSoundCue = useCallback(async () => {
    try {
      await daemonClient.testSound();
      showToast('Kayıt ses efekti çalındı', 'Klip alındığında bu onay sesi duyulur');
    } catch (err) {
      showToast('Ses efekti çalınamadı', String((err as Error)?.message ?? err));
    }
  }, [showToast]);

  const handleAddLiveBookmark = useCallback(async () => {
    try {
      await daemonClient.addBookmark();
      await refreshStatus();
      showToast('Canlı işaret eklendi', 'Sonraki kaydedilen klibe işlenecek');
    } catch (err) {
      showToast('İşaret eklenemedi', String((err as Error)?.message ?? err));
    }
  }, [refreshStatus, showToast]);

  const handleToggleOnDemandBuffer = useCallback(async () => {
    const currentlyRecording = daemonStatus?.capture_backend === 'recording';
    try {
      await daemonClient.setBufferOn(!currentlyRecording);
      await refreshStatus();
    } catch (err) {
      showToast('Tampon durumu değiştirilemedi', String((err as Error)?.message ?? err));
    }
  }, [daemonStatus?.capture_backend, refreshStatus, showToast]);

  const handleUpdateAudioConfig = useCallback(
    (patch: Partial<DaemonAudioConfig>, toastTitle?: string) => {
      if (!daemonConfig) return;
      const current: DaemonAudioConfig = {
        game: daemonConfig.audio.game,
        mic: daemonConfig.audio.mic,
        game_device: daemonConfig.audio.game_device ?? null,
        mic_device: daemonConfig.audio.mic_device ?? null,
        game_volume_pct: daemonConfig.audio.game_volume_pct ?? 100,
        mic_volume_pct: daemonConfig.audio.mic_volume_pct ?? 100,
        separate_tracks: daemonConfig.audio.separate_tracks ?? false,
      };
      saveDaemonConfig(
        {
          ...daemonConfig,
          audio: { ...current, ...patch },
        },
        toastTitle
      );
    },
    [daemonConfig, saveDaemonConfig]
  );

  const handleUpdateDisplayConfig = useCallback(
    (patch: Partial<DaemonDisplayConfig>, toastTitle?: string) => {
      if (!daemonConfig) return;
      const current: DaemonDisplayConfig = {
        monitor: daemonConfig.display?.monitor ?? null,
        resolution: daemonConfig.display?.resolution ?? 'native',
        show_cursor: daemonConfig.display?.show_cursor ?? true,
      };
      saveDaemonConfig(
        {
          ...daemonConfig,
          display: { ...current, ...patch },
        },
        toastTitle
      );
    },
    [daemonConfig, saveDaemonConfig]
  );

  const handleToggleAudioTrack = useCallback(
    (track: 'game' | 'mic', enabled: boolean) => {
      handleUpdateAudioConfig(
        { [track]: enabled },
        track === 'mic'
          ? `Mikrofon kaydı ${enabled ? 'açıldı' : 'kapatıldı'}`
          : `Oyun/sistem sesi ${enabled ? 'açıldı' : 'kapatıldı'}`
      );
    },
    [handleUpdateAudioConfig]
  );

  const handleAddGameProfile = useCallback(
    async (profile: DaemonGameProfile) => {
      if (!daemonConfig) {
        return { ok: false, error: 'Daemon bağlı değil' };
      }
      const nextGames = [
        profile,
        ...daemonConfig.games.filter(
          (g) => g.name.toLowerCase() !== profile.name.toLowerCase()
        ),
      ];
      return saveDaemonConfig(
        { ...daemonConfig, games: nextGames },
        `Oyun kuralı eklendi: ${profile.name}`
      );
    },
    [daemonConfig, saveDaemonConfig]
  );

  const handleDeleteGameProfile = useCallback(
    async (name: string) => {
      if (!daemonConfig) return;
      const nextGames = daemonConfig.games.filter((g) => g.name !== name);
      await saveDaemonConfig(
        { ...daemonConfig, games: nextGames },
        `Oyun kuralı kaldırıldı: ${name}`
      );
    },
    [daemonConfig, saveDaemonConfig]
  );

  const handleWatchSteamGame = useCallback(
    (game: SteamGameItem, suggestedProfile: Omit<AutoCaptureProfile, 'id'>) => {
      handleAddGameProfile({
        name: game.name,
        app_ids: suggestedProfile.binaryName ? [suggestedProfile.binaryName] : [],
        steam_app_id: game.appId,
      });
    },
    [handleAddGameProfile]
  );

  const handleToggleFavorite = useCallback(
    async (clipId: string) => {
      const target = clips.find((c) => c.id === clipId);
      if (!target) return;
      try {
        const updated = await daemonClient.updateClip(clipId, {
          favorite: !target.favorite,
        });
        setClips((prev) =>
          prev.map((c) => (c.id === clipId ? daemonClipToUi(updated) : c))
        );
      } catch (err) {
        showToast('Favori güncellenemedi', String((err as Error)?.message ?? err));
      }
    },
    [clips, showToast]
  );

  const handleDeleteClip = useCallback(
    async (clipId: string) => {
      try {
        await daemonClient.deleteClip(clipId);
        await refreshLibrary();
        showToast('Kayıt diskten silindi', `${clipId}.mp4 kaldırıldı`);
      } catch (err) {
        showToast('Kayıt silinemedi', String((err as Error)?.message ?? err));
      }
    },
    [refreshLibrary, showToast]
  );

  const handleCreateFolder = useCallback(
    async (rawName: string): Promise<{ ok: boolean; error?: string }> => {
      try {
        const res = await daemonClient.createFolder(rawName);
        setFolders(res.folders);
        setFilter((prev) => ({ ...prev, folder: rawName.trim() }));
        return { ok: true };
      } catch (err) {
        return { ok: false, error: String((err as Error)?.message ?? err) };
      }
    },
    []
  );

  const handleSaveClipEdits = useCallback(
    async (updated: GameClip) => {
      try {
        const res = await daemonClient.updateClip(updated.id, {
          title: updated.title,
          folder: updated.folder,
          trim_start_sec: updated.trimStartSec,
          trim_end_sec: updated.trimEndSec,
          playback_speed: updated.playbackSpeed,
          aspect_mode: updated.aspectMode,
          overlay_caption: updated.overlayCaption,
          is_edited: true,
          bookmarks: updated.bookmarks.map((b) => ({
            id: b.id,
            time_sec: b.timeSec,
            label: b.label,
            kind: b.kind,
          })),
          audio_tracks: updated.audioTracks.map((t) => ({
            id: t.id,
            label: t.label,
            volume: t.volume,
            muted: t.muted,
          })),
        });
        setClips((prev) =>
          prev.map((c) => (c.id === updated.id ? daemonClipToUi(res) : c))
        );
        showToast('Klip düzenlemeleri kaydedildi', `${updated.id}.json güncellendi`);
      } catch (err) {
        showToast('Klip güncellenemedi', String((err as Error)?.message ?? err));
      }
    },
    [showToast]
  );

  const handleConfirmExport = useCallback(
    async (clipId: string, preset: ExportPreset): Promise<DaemonExportResult> => {
      const res = await daemonClient.exportClip(clipId, preset.id);
      showToast(
        'Dışa aktarma tamamlandı',
        `${preset.label} · ${(res.size_bytes / (1024 * 1024)).toFixed(1)} MB`
      );
      return res;
    },
    [showToast]
  );

  const filteredClips = useMemo(
    () => filterAndSortClips(clips, filter),
    [clips, filter]
  );

  const activeEditorClip = useMemo(
    () => clips.find((c) => c.id === selectedEditorClipId) ?? clips[0] ?? null,
    [clips, selectedEditorClipId]
  );

  const isInGame = Boolean(daemonStatus?.in_game);
  const activeWatchedGame =
    daemonStatus?.current_game?.name ?? lastSyncedGame;
  const postGameSync: PostGameSyncState = useMemo(() => {
    const cat = inferCategoryForGame(lastSyncedGame);
    return {
      isInGame,
      activeGame: activeWatchedGame,
      pendingSyncGame: daemonStatus?.pending_sync?.game ?? null,
      lastSyncedGame,
      lastSyncedCategory: daemonStatus?.pending_sync?.category ?? cat.id,
      lastSyncedAtLabel,
    };
  }, [activeWatchedGame, daemonStatus?.pending_sync, isInGame, lastSyncedAtLabel, lastSyncedGame]);

  const detectedPlayedGames = useMemo(
    () => detectPlayedGamesFromClips(clips, lastSyncedGame),
    [clips, lastSyncedGame]
  );

  const osdCornerClasses =
    settings.osdCorner === 'top-left'
      ? 'top-20 left-6'
      : settings.osdCorner === 'bottom-left'
      ? 'bottom-6 left-6'
      : settings.osdCorner === 'top-right'
      ? 'top-20 right-6'
      : 'bottom-6 right-6';

  return (
    <div className="min-h-screen lg:h-screen lg:overflow-hidden bg-[#131312] text-[#F4F1EC] flex flex-col lg:flex-row">
      <Sidebar
        activeSection={activeSection}
        onSelectSection={setActiveSection}
        clipCount={clips.length}
        settings={settings}
        daemonOnline={daemonOnline}
        daemonStatus={daemonStatus}
        isSavingClip={isSavingClip}
        onQuickSaveBuffer={handleQuickSaveBuffer}
        onAddLiveBookmark={handleAddLiveBookmark}
        onToggleOnDemandBuffer={handleToggleOnDemandBuffer}
      />

      <div className="flex-1 flex flex-col min-w-0">
        <TopBar
          activeSection={activeSection}
          activeClipTitle={activeEditorClip?.title}
          activeGameFilter={filter.game}
          daemonOnline={daemonOnline}
          daemonStatus={daemonStatus}
          settings={settings}
          isSavingClip={isSavingClip}
          onQuickSaveBuffer={handleQuickSaveBuffer}
        />

        {!daemonOnline && (
          <div
            role="alert"
            className="px-6 py-2.5 bg-[#361D1A] border-b border-[#C75C52]/40 text-xs text-[#F4D9D6] flex items-center justify-between gap-4"
          >
            <div className="flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0" strokeWidth={1.5} />
              <span>
                <strong>blaze-motiond</strong> arka plan servisi çalışmıyor. Kayıt, galeri ve ayarlar servis bağlandığında otomatik etkinleşir.
              </span>
            </div>
            <button
              type="button"
              onClick={bootstrapFromDaemon}
              className="px-2.5 py-1 rounded bg-[#222120] hover:bg-[#292826] text-[#F4F1EC] font-medium shrink-0"
            >
              Tekrar bağlan
            </button>
          </div>
        )}

        <main className="flex-1 overflow-y-auto">
          {activeSection === ActiveSection.TrendingGames && (
            <TrendingGamesView
              activeWatchedGame={activeWatchedGame}
              watchedProfileGames={(daemonConfig?.games ?? []).map((g) => g.name)}
              detectedGames={detectedPlayedGames}
              postGameSync={postGameSync}
              syncGeneration={syncGeneration}
              onSelectDetectedGame={(g) => {
                if (!isInGame) {
                  setLastSyncedGame(g);
                  setLastSyncedAtLabel('Kayıt geçmişinden seçildi');
                  setSyncGeneration((n) => n + 1);
                }
              }}
              onEnterGameSession={() =>
                showToast(
                  'Otomatik Niri algılama aktif',
                  'Oyun penceresi açıldığında oturum kendiliğinden başlar'
                )
              }
              onExitGameSession={() =>
                showToast(
                  'Otomatik Niri algılama aktif',
                  'Oyun kapandığında öneriler kendiliğinden yenilenir'
                )
              }
              onWatchSteamGame={handleWatchSteamGame}
            />
          )}

          {activeSection === ActiveSection.HomeRecorder && (
            <SettingsView
              settings={settings}
              daemonOnline={daemonOnline}
              daemonConfig={daemonConfig}
              daemonConfigToml={daemonConfigToml}
              gpuReport={gpuReport}
              audioNodes={rawAudioNodes}
              displays={displays}
              isInGame={isInGame}
              isRecording={daemonOnline && daemonStatus?.capture_backend === 'recording'}
              isSavingClip={isSavingClip}
              isProbingGpus={isProbingGpus}
              isRefreshingAudio={isRefreshingAudio}
              isRefreshingDisplays={isRefreshingDisplays}
              recentClips={clips}
              pendingBookmarksCount={daemonStatus?.pending_bookmarks ?? 0}
              onUpdateSettings={handleUpdateSettings}
              onUpdateDaemonConfig={handleUpdateDaemonConfig}
              onUpdateAudioConfig={handleUpdateAudioConfig}
              onUpdateDisplayConfig={handleUpdateDisplayConfig}
              onUpdateHotkey={handleUpdateHotkey}
              onInstallNiriBinds={handleInstallNiriBinds}
              onTestSoundCue={handleTestSoundCue}
              onRefreshGpus={handleRefreshGpus}
              onRefreshAudioNodes={refreshAudioNodes}
              onRefreshDisplays={refreshDisplays}
              onResetDefaults={() => {
                if (!daemonConfig) return;
                saveDaemonConfig(
                  {
                    ...daemonConfig,
                    replay_buffer_sec: 30,
                    extended_buffer_sec: 120,
                    post_trigger_tail_sec: 0,
                    bitrate_kbps: 20_000,
                    fps: 60,
                    buffer_mode: 'in-game',
                    osd_enabled: true,
                    osd_sound_cue: true,
                    stop_on_window_close: true,
                    gpu: { mode: 'auto', device: null, codec: 'auto' },
                    audio: {
                      game: true,
                      mic: false,
                      game_device: null,
                      mic_device: null,
                      game_volume_pct: 100,
                      mic_volume_pct: 100,
                      separate_tracks: false,
                    },
                    display: {
                      monitor: null,
                      resolution: 'native',
                      show_cursor: true,
                    },
                  },
                  'Varsayılan ayarlar yüklendi'
                );
              }}
              onQuickSaveBuffer={handleQuickSaveBuffer}
              onOpenGallery={() => setActiveSection(ActiveSection.Library)}
              onOpenClipInEditor={(clipId) => {
                setSelectedEditorClipId(clipId);
                setActiveSection(ActiveSection.Editor);
              }}
            />
          )}

          {activeSection === ActiveSection.Library && (
            <LibraryView
              clips={clips}
              filteredClips={filteredClips}
              filter={filter}
              folders={folders}
              settings={settings}
              onUpdateFilter={(patch) =>
                setFilter((prev) => ({ ...prev, ...patch }))
              }
              onResetFilter={() =>
                setFilter({
                  query: '',
                  game: 'Tümü',
                  status: 'all',
                  folder: 'Tümü',
                  sortBy: 'newest',
                })
              }
              onCreateFolder={handleCreateFolder}
              onOpenEditor={(clipId) => {
                setSelectedEditorClipId(clipId);
                setActiveSection(ActiveSection.Editor);
              }}
              onToggleFavorite={handleToggleFavorite}
              onOpenExport={setExportingClip}
              onDeleteClip={handleDeleteClip}
              onQuickSaveBuffer={() => handleQuickSaveBuffer(false)}
            />
          )}

          {activeSection === ActiveSection.Editor && (
            <EditorView
              clip={activeEditorClip}
              allClips={clips}
              folders={folders}
              onSelectClip={setSelectedEditorClipId}
              onBackToLibrary={() => setActiveSection(ActiveSection.Library)}
              onSaveClipEdits={handleSaveClipEdits}
              onOpenExport={setExportingClip}
            />
          )}

          {activeSection === ActiveSection.AudioMixer && (
            <AudioMixerView
              nodes={pipewireNodes}
              daemonOnline={daemonOnline}
              daemonConfig={daemonConfig}
              isRefreshing={isRefreshingAudio}
              onRefreshNodes={refreshAudioNodes}
              onToggleAudioTrack={handleToggleAudioTrack}
              onUpdateAudioConfig={handleUpdateAudioConfig}
            />
          )}

          {activeSection === ActiveSection.AutoCapture && (
            <AutoCaptureView
              games={daemonConfig?.games ?? []}
              daemonOnline={daemonOnline}
              settings={settings}
              onAddGameProfile={handleAddGameProfile}
              onDeleteGameProfile={handleDeleteGameProfile}
              onUpdateSettings={handleUpdateSettings}
            />
          )}
        </main>
      </div>

      <ExportModal
        clip={exportingClip}
        isInGame={isInGame}
        onClose={() => setExportingClip(null)}
        onConfirmExport={handleConfirmExport}
      />

      {osdToast && (
        <div
          role="status"
          aria-live="polite"
          className={`fixed z-40 ${osdCornerClasses} max-w-sm bg-[#222120] border border-white/[0.14] rounded-xl px-4 py-3 shadow-xl flex items-start justify-between gap-3`}
        >
          <div className="min-w-0">
            <div className="text-xs font-medium text-[#F4F1EC]">
              {osdToast.title}
            </div>
            <div className="text-xs text-[#A6A19B] mt-0.5 font-mono tabular-nums break-all">
              {osdToast.detail}
            </div>
          </div>
          <button
            type="button"
            onClick={() => setOsdToast(null)}
            aria-label="Bildirimi kapat"
            className="text-[#75706A] hover:text-[#F4F1EC] shrink-0"
          >
            <X className="w-4 h-4" strokeWidth={1.5} />
          </button>
        </div>
      )}
    </div>
  );
}
