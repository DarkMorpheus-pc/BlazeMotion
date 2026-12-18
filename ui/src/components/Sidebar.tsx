import React from 'react';
import {
  Compass,
  Film,
  Power,
  Radio,
  Scissors,
  Sliders,
  Zap,
} from 'lucide-react';
import { DaemonBufferMode, DaemonStatus } from '../api/daemonClient';
import { ActiveSection, RecorderSettings } from '../types/clip';
import { formatBufferDurationLabel } from '../utils/clipLogic';

interface SidebarProps {
  activeSection: ActiveSection;
  onSelectSection: (section: ActiveSection) => void;
  clipCount: number;
  settings: RecorderSettings;
  daemonOnline: boolean;
  daemonStatus: DaemonStatus | null;
  isSavingClip: boolean;
  onQuickSaveBuffer: (long?: boolean) => void;
  onAddLiveBookmark: () => void;
  onToggleOnDemandBuffer: () => void;
}

const BUFFER_MODE_LABELS: Record<DaemonBufferMode, string> = {
  always: 'Her zaman açık',
  'in-game': 'Yalnızca oyunda',
  'on-demand': 'Talep üzerine',
};

export const Sidebar: React.FC<SidebarProps> = ({
  activeSection,
  onSelectSection,
  clipCount,
  settings,
  daemonOnline,
  daemonStatus,
  isSavingClip,
  onQuickSaveBuffer,
  onAddLiveBookmark,
  onToggleOnDemandBuffer,
}) => {
  const isRecording = daemonOnline && daemonStatus?.capture_backend === 'recording';
  const isInGame = Boolean(daemonStatus?.in_game);
  const currentGameName = daemonStatus?.current_game?.name ?? null;
  const bufferFilledSec = daemonStatus?.buffer_filled_secs ?? 0;
  const bufferMB = Math.round(((daemonStatus?.buffer_bytes ?? 0) / (1024 * 1024)) * 10) / 10;
  const pendingBookmarksCount = daemonStatus?.pending_bookmarks ?? 0;
  const bufferMode: DaemonBufferMode = daemonStatus?.buffer_mode ?? 'in-game';
  const activeEnc = daemonStatus?.active_encoder;

  const saveHotkey =
    settings.hotkeys.find((h) => h.id === 'save-clip')?.combo ?? 'F8';
  const bookmarkHotkey =
    settings.hotkeys.find((h) => h.id === 'add-bookmark')?.combo ?? 'F10';

  const fillRatio = Math.min(
    100,
    Math.round((bufferFilledSec / Math.max(1, settings.replayBufferSec)) * 100)
  );

  const navItems: {
    id: ActiveSection;
    label: string;
    icon: React.ReactNode;
    meta?: string;
  }[] = [
    {
      id: ActiveSection.HomeRecorder,
      label: 'Kayıt ve kısayollar',
      icon: <Radio className="w-4 h-4 shrink-0" strokeWidth={1.5} />,
    },
    {
      id: ActiveSection.TrendingGames,
      label: 'Trend ve yeni oyunlar',
      icon: <Compass className="w-4 h-4 shrink-0" strokeWidth={1.5} />,
    },
    {
      id: ActiveSection.Library,
      label: 'Galeri ve kayıtlar',
      icon: <Film className="w-4 h-4 shrink-0" strokeWidth={1.5} />,
      meta: String(clipCount),
    },
    {
      id: ActiveSection.Editor,
      label: 'Düzenleme stüdyosu',
      icon: <Scissors className="w-4 h-4 shrink-0" strokeWidth={1.5} />,
    },
    {
      id: ActiveSection.AudioMixer,
      label: 'PipeWire ses mikseri',
      icon: <Sliders className="w-4 h-4 shrink-0" strokeWidth={1.5} />,
    },
    {
      id: ActiveSection.AutoCapture,
      label: 'Oyun algılama',
      icon: <Zap className="w-4 h-4 shrink-0" strokeWidth={1.5} />,
    },
  ];

  return (
    <aside
      aria-label="Ana gezinme kenar çubuğu"
      className="w-full lg:w-64 lg:h-screen shrink-0 bg-[#1A1918] border-b lg:border-b-0 lg:border-r border-white/[0.08] flex flex-col justify-between"
    >
      <div>
        <div className="h-14 px-4 border-b border-white/[0.08] flex items-center justify-between gap-2">
          <button
            type="button"
            onClick={() => onSelectSection(ActiveSection.HomeRecorder)}
            className="flex items-center gap-2.5 text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850] rounded shrink-0"
          >
            <svg
              width="18"
              height="18"
              viewBox="0 0 18 18"
              fill="none"
              aria-hidden="true"
              className="shrink-0"
            >
              <circle
                cx="9"
                cy="9"
                r="7"
                stroke={isRecording ? '#C86850' : '#75706A'}
                strokeWidth="2"
                strokeDasharray="33 11"
                strokeLinecap="round"
              />
              <circle cx="9" cy="9" r="2.75" fill={isRecording ? '#C86850' : '#75706A'} />
            </svg>
            <span className="text-[15px] font-medium tracking-tight text-[#F4F1EC] whitespace-nowrap">
              Blaze Motion
            </span>
          </button>
          <span
            data-testid="daemon-status-badge"
            className={`text-[11px] font-mono px-1.5 py-0.5 rounded ${
              !daemonOnline
                ? 'bg-[#361D1A] text-[#F4D9D6]'
                : isRecording
                ? 'bg-[#2B1F1C] text-[#DE836C]'
                : 'bg-[#222120] text-[#A6A19B]'
            }`}
          >
            {!daemonOnline ? 'Kapalı' : isRecording ? 'REC' : 'Bekle'}
          </span>
        </div>

        <nav aria-label="Çalışma alanı bölümleri" className="p-3">
          <div className="flex lg:flex-col gap-0.5 overflow-x-auto pb-1 lg:pb-0">
            {navItems.map((item) => {
              const isActive = activeSection === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => onSelectSection(item.id)}
                  aria-current={isActive ? 'page' : undefined}
                  className={`h-9 flex items-center justify-between gap-3 px-3 rounded-lg text-[13px] transition-colors duration-150 whitespace-nowrap shrink-0 lg:w-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850] ${
                    isActive
                      ? 'surface-active font-medium text-[#F4F1EC]'
                      : 'font-normal text-[#A6A19B] hover:text-[#F4F1EC] hover:bg-[#21201F]'
                  }`}
                >
                  <span className="flex items-center gap-2.5">
                    <span
                      className={`w-4 h-4 flex items-center justify-center shrink-0 ${
                        isActive ? 'text-[#DE836C]' : 'text-[#75706A]'
                      }`}
                    >
                      {item.icon}
                    </span>
                    <span>{item.label}</span>
                  </span>
                  {item.meta !== undefined && (
                    <span className="text-xs font-mono tabular-nums text-[#75706A]">
                      {item.meta}
                    </span>
                  )}
                </button>
              );
            })}
          </div>
        </nav>
      </div>

      {/* Live Replay Buffer Dock driven by real blaze-motiond telemetry */}
      <div className="hidden lg:block p-4 border-t border-white/[0.08] space-y-3 bg-[#161514]">
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="font-medium text-[#F4F1EC] whitespace-nowrap">
            Döngüsel tampon
          </span>
          <span className="font-mono tabular-nums text-[#DE836C] whitespace-nowrap">
            {bufferFilledSec} / {formatBufferDurationLabel(settings.replayBufferSec, true)}
          </span>
        </div>

        <div
          role="progressbar"
          aria-label="Geriye dönük RAM tampon doluluk oranı"
          aria-valuenow={bufferFilledSec}
          aria-valuemin={0}
          aria-valuemax={settings.replayBufferSec}
          className="w-full h-1 bg-[#252422] rounded-full overflow-hidden"
        >
          <div
            className="h-full bg-[#C86850] transition-transform duration-150 origin-left"
            style={{ transform: `scaleX(${fillRatio / 100})` }}
          />
        </div>

        <div className="space-y-1">
          <div className="flex items-center justify-between gap-2 text-xs">
            <span className="text-[#A6A19B]">Niri algılama</span>
            <span className="font-mono text-[11px] text-[#75706A]">
              {BUFFER_MODE_LABELS[bufferMode]}
            </span>
          </div>
          <div
            data-testid="live-detected-game"
            className="w-full px-2.5 py-1.5 text-xs bg-[#222120] border border-white/[0.08] rounded-lg text-[#F4F1EC] truncate"
          >
            {!daemonOnline
              ? 'blaze-motiond bağlı değil'
              : currentGameName
              ? `${currentGameName} (Oyun)`
              : 'Masaüstü (Oyun bekleniyor)'}
          </div>
        </div>

        <div className="text-xs text-[#75706A] font-mono tabular-nums flex items-center justify-between gap-2 min-w-0">
          <span className={`truncate ${isInGame ? 'text-[#C99E67]' : 'text-[#75706A]'}`}>
            {isInGame
              ? 'Ağ kilitli'
              : activeEnc
              ? `${activeEnc.encoder}${activeEnc.zero_copy ? ' · 0-copy' : ''}`
              : daemonStatus?.capture_backend ?? '—'}
          </span>
          <span className="whitespace-nowrap shrink-0">RAM · {bufferMB} MB</span>
        </div>

        {bufferMode === 'on-demand' && (
          <button
            type="button"
            disabled={!daemonOnline}
            onClick={onToggleOnDemandBuffer}
            className="w-full h-8 px-2.5 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 text-[#F4F1EC] border border-white/[0.12] font-medium text-xs transition-colors duration-150 flex items-center justify-center gap-1.5"
          >
            <Power className="w-3.5 h-3.5 text-[#DE836C]" strokeWidth={1.5} />
            <span>{isRecording ? 'Tamponu durdur' : 'Tamponu başlat'}</span>
          </button>
        )}

        <div className="grid grid-cols-2 gap-2 pt-1">
          <button
            type="button"
            disabled={!isRecording || isSavingClip}
            onClick={() => onQuickSaveBuffer(false)}
            className="h-8 px-2.5 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 text-[#F4F1EC] border border-white/[0.12] font-medium text-xs transition-colors duration-150 flex items-center justify-center gap-1.5 whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
          >
            <span>{isSavingClip ? 'Kaydediyor' : 'Kliple'}</span>
            <kbd className="font-mono text-[11px] text-[#DE836C]">{saveHotkey}</kbd>
          </button>
          <button
            type="button"
            disabled={!isRecording}
            onClick={onAddLiveBookmark}
            className="h-8 px-2.5 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 text-[#F4F1EC] border border-white/[0.08] font-normal text-xs transition-colors duration-150 flex items-center justify-center gap-1.5 whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
          >
            <span>
              İşaret{pendingBookmarksCount > 0 ? ` (${pendingBookmarksCount})` : ''}
            </span>
            <kbd className="font-mono text-[11px] text-[#A6A19B]">
              {bookmarkHotkey}
            </kbd>
          </button>
        </div>
      </div>
    </aside>
  );
};
