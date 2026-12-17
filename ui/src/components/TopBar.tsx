import React from 'react';
import { DaemonStatus } from '../api/daemonClient';
import { ActiveSection, RecorderSettings } from '../types/clip';
import { formatBufferDurationLabel } from '../utils/clipLogic';

interface TopBarProps {
  activeSection: ActiveSection;
  activeClipTitle?: string;
  activeGameFilter: string;
  daemonOnline: boolean;
  daemonStatus: DaemonStatus | null;
  settings: RecorderSettings;
  isSavingClip: boolean;
  onQuickSaveBuffer: (long?: boolean) => void;
}

const SECTION_LABELS: Record<ActiveSection, string> = {
  [ActiveSection.HomeRecorder]: 'Kayıt ve kısayollar',
  [ActiveSection.TrendingGames]: 'Trend ve yeni oyunlar',
  [ActiveSection.Library]: 'Galeri ve kayıtlar',
  [ActiveSection.Editor]: 'Düzenleme stüdyosu',
  [ActiveSection.AudioMixer]: 'PipeWire ses mikseri',
  [ActiveSection.AutoCapture]: 'Oyun algılama',
};

export const TopBar: React.FC<TopBarProps> = ({
  activeSection,
  activeClipTitle,
  activeGameFilter,
  daemonOnline,
  daemonStatus,
  settings,
  isSavingClip,
  onQuickSaveBuffer,
}) => {
  const isRecording = daemonOnline && daemonStatus?.capture_backend === 'recording';
  const activeGame = daemonStatus?.current_game?.name;
  const saveHotkey =
    settings.hotkeys.find((h) => h.id === 'save-clip')?.combo ?? 'F8';
  const longHotkey =
    settings.hotkeys.find((h) => h.id === 'save-long-clip')?.combo ?? 'Shift+F8';
  const compactDur = formatBufferDurationLabel(settings.replayBufferSec, true);
  const compactLongDur = formatBufferDurationLabel(settings.extendedBufferSec, true);

  const contextTrail =
    activeSection === ActiveSection.Editor && activeClipTitle
      ? activeClipTitle
      : activeSection === ActiveSection.Library && activeGameFilter !== 'Tümü'
      ? activeGameFilter
      : !daemonOnline
      ? 'Arka plan servisi kapalı'
      : activeGame
      ? `Aktif oyun: ${activeGame}`
      : `Masaüstü · ${daemonStatus?.active_encoder?.connector ?? 'Niri'}`;

  return (
    <header className="h-14 px-4 sm:px-6 border-b border-white/[0.08] bg-[#1A1918] flex items-center justify-between gap-4 sm:gap-8 shrink-0">
      <nav
        aria-label="Bulunulan sayfa yolu"
        className="flex items-center gap-2 text-xs sm:text-[13px] min-w-0"
      >
        <span className="font-medium text-[#F4F1EC] whitespace-nowrap shrink-0">
          {SECTION_LABELS[activeSection]}
        </span>
        <span aria-hidden="true" className="text-[#75706A] hidden md:inline">
          ·
        </span>
        <span className="text-[#A6A19B] truncate max-w-[320px] hidden md:inline">
          {contextTrail}
        </span>
      </nav>

      <div className="flex items-center gap-2 shrink-0">
        <button
          type="button"
          disabled={!isRecording || isSavingClip}
          onClick={() => onQuickSaveBuffer(true)}
          className="h-9 px-3 rounded-lg text-xs font-medium border bg-[#222120] border-white/[0.08] text-[#F4F1EC] hover:bg-[#292826] disabled:opacity-40 transition-colors duration-150 hidden sm:flex items-center gap-2 whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
        >
          <span>Uzun ({compactLongDur})</span>
          <kbd className="px-1.5 py-0.5 rounded bg-[#131312] font-mono text-[11px] text-[#A6A19B]">
            {longHotkey}
          </kbd>
        </button>

        <button
          type="button"
          disabled={!isRecording || isSavingClip}
          onClick={() => onQuickSaveBuffer(false)}
          className="h-9 px-3.5 rounded-lg bg-[#C86850] hover:bg-[#D4745C] disabled:opacity-40 text-[#131312] text-xs font-medium transition-colors duration-150 flex items-center gap-2 whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#DE836C]"
        >
          <span>{isSavingClip ? 'Kaydediliyor...' : `Son ${compactDur} kliple`}</span>
          <kbd className="px-1.5 py-0.5 rounded bg-black/15 font-mono text-[11px] font-medium">
            {saveHotkey}
          </kbd>
        </button>
      </div>
    </header>
  );
};
