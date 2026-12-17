import React, { useState } from 'react';
import {
  LayoutGrid,
  List,
  Search,
} from 'lucide-react';
import {
  ClipSortBy,
  ClipStatusFilter,
  GameClip,
  LibraryFilterState,
  RecorderSettings,
} from '../types/clip';
import {
  formatBufferDurationLabel,
  groupClipsByDaySection,
} from '../utils/clipLogic';
import { ClipCard } from './ClipCard';

interface LibraryViewProps {
  clips: GameClip[];
  filteredClips: GameClip[];
  filter: LibraryFilterState;
  folders: string[];
  settings: RecorderSettings;
  onUpdateFilter: (patch: Partial<LibraryFilterState>) => void;
  onResetFilter: () => void;
  onCreateFolder: (folderName: string) => Promise<{ ok: boolean; error?: string }>;
  onOpenEditor: (clipId: string) => void;
  onToggleFavorite: (clipId: string) => void;
  onOpenExport: (clip: GameClip) => void;
  onDeleteClip: (clipId: string) => void;
  onQuickSaveBuffer: () => void;
}

export const LibraryView: React.FC<LibraryViewProps> = ({
  clips,
  filteredClips,
  filter,
  folders,
  settings,
  onUpdateFilter,
  onResetFilter,
  onCreateFolder,
  onOpenEditor,
  onToggleFavorite,
  onOpenExport,
  onDeleteClip,
  onQuickSaveBuffer,
}) => {
  const [layoutMode, setLayoutMode] = useState<'grid' | 'list'>('grid');
  const [showFolderForm, setShowFolderForm] = useState(false);
  const [newFolderInput, setNewFolderInput] = useState('');
  const [folderError, setFolderError] = useState<string | null>(null);

  const uniqueGames = [
    'Tümü',
    ...Array.from(new Set(clips.map((c) => c.game))),
  ];

  const totalSizeMB =
    Math.round(clips.reduce((acc, c) => acc + c.sizeMB, 0) * 10) / 10;
  const totalSizeGB = (totalSizeMB / 1024).toFixed(2);
  const hasQuota = settings.maxStorageQuotaGB > 0;
  const quotaPct = hasQuota
    ? Math.min(100, Math.round((totalSizeMB / (settings.maxStorageQuotaGB * 1024)) * 100))
    : 0;

  const statusTabs: { id: ClipStatusFilter; label: string }[] = [
    { id: 'all', label: 'Tümü' },
    { id: 'favorites', label: 'Favoriler' },
    { id: 'auto', label: 'Otomatik' },
    { id: 'edited', label: 'Düzenlenenler' },
  ];

  const handleFolderSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const res = await onCreateFolder(newFolderInput);
    if (!res.ok) {
      setFolderError(res.error ?? 'Geçerli bir klasör adı girin');
      return;
    }
    setFolderError(null);
    setNewFolderInput('');
    setShowFolderForm(false);
  };

  return (
    <div className="p-6 max-w-[1440px] mx-auto space-y-6">
      {/* Header & Clean Number-Only Storage Summary (no decorative icon filler) */}
      <div className="flex flex-col md:flex-row md:items-end justify-between gap-4 pb-5 border-b border-white/[0.08]">
        <div>
          <h1 className="text-xl font-medium tracking-tight text-[#F4F1EC] text-balance">
            Galeri ve kayıtlar
          </h1>
          <p className="text-[13px] text-[#A6A19B] mt-1">
            {settings.storageDirectory} dizinindeki yerel oyun klipleri
          </p>
        </div>

        <div className="flex items-center gap-6 text-xs text-[#A6A19B] shrink-0">
          <div>
            <div className="text-[#F4F1EC] font-medium font-mono tabular-nums">
              {totalSizeMB} MB ({totalSizeGB} /{' '}
              {hasQuota ? `${settings.maxStorageQuotaGB} GB` : 'Sınırsız'})
            </div>
            <div className="text-[#75706A] mt-0.5">
              {hasQuota ? `Kotanın %${quotaPct} kadarı kullanımda` : 'Depolama kotası sınırsız'}
            </div>
          </div>
          <div className="h-7 w-px bg-white/[0.08]" />
          <div className="font-mono tabular-nums">
            <div className="text-[#F4F1EC] font-medium">{clips.length} kayıt</div>
            <div className="text-[#75706A] mt-0.5">
              {clips.filter((c) => c.isEdited).length} düzenlendi
            </div>
          </div>
        </div>
      </div>

      {/* Filter & Search Controls on 4px grid */}
      <div className="space-y-3">
        <div className="flex flex-col md:flex-row md:items-center justify-between gap-3">
          <div
            role="group"
            aria-label="Klip durumu filtresi"
            className="flex items-center gap-1 p-1 bg-[#1A1918] border border-white/[0.08] rounded-lg overflow-x-auto shrink-0"
          >
            {statusTabs.map((tab) => {
              const active = filter.status === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => onUpdateFilter({ status: tab.id })}
                  aria-pressed={active}
                  className={`h-7 px-3 rounded-[6px] text-xs transition-colors duration-150 whitespace-nowrap shrink-0 ${
                    active
                      ? 'surface-active font-medium text-[#F4F1EC]'
                      : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                  }`}
                >
                  {tab.label}
                </button>
              );
            })}
          </div>

          <div className="flex items-center gap-2">
            <div className="relative flex-1 md:w-64">
              <Search
                className="w-4 h-4 text-[#75706A] absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none"
                strokeWidth={1.5}
              />
              <input
                type="search"
                aria-label="Klip veya oyun ara"
                placeholder="Klip veya oyun ara"
                value={filter.query}
                onChange={(e) => onUpdateFilter({ query: e.target.value })}
                className="w-full h-9 pl-9 pr-3 bg-[#1A1918] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] placeholder:text-[#75706A] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
              />
            </div>

            <div
              role="group"
              aria-label="Görünüm düzeni"
              className="flex items-center p-1 bg-[#1A1918] border border-white/[0.08] rounded-lg shrink-0"
            >
              <button
                type="button"
                onClick={() => setLayoutMode('grid')}
                aria-label="Izgara görünümü"
                aria-pressed={layoutMode === 'grid'}
                className={`h-7 w-7 rounded-[5px] flex items-center justify-center transition-colors duration-150 ${
                  layoutMode === 'grid'
                    ? 'surface-active text-[#F4F1EC]'
                    : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                }`}
              >
                <LayoutGrid className="w-4 h-4" strokeWidth={1.5} />
              </button>
              <button
                type="button"
                onClick={() => setLayoutMode('list')}
                aria-label="Liste görünümü"
                aria-pressed={layoutMode === 'list'}
                className={`h-7 w-7 rounded-[5px] flex items-center justify-center transition-colors duration-150 ${
                  layoutMode === 'list'
                    ? 'surface-active text-[#F4F1EC]'
                    : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                }`}
              >
                <List className="w-4 h-4" strokeWidth={1.5} />
              </button>
            </div>
          </div>
        </div>

        {/* Row 2: Game Category Filter Bar + Folder & Sort Controls */}
        <div className="flex flex-col xl:flex-row xl:items-center justify-between gap-3">
          <div
            role="group"
            aria-label="Oyuna göre filtrele"
            className="flex items-center gap-2 overflow-x-auto pb-1 xl:pb-0"
          >
            {uniqueGames.map((gameName) => {
              const active = filter.game === gameName;
              const count =
                gameName === 'Tümü'
                  ? clips.length
                  : clips.filter((c) => c.game === gameName).length;
              return (
                <button
                  key={gameName}
                  type="button"
                  onClick={() => onUpdateFilter({ game: gameName })}
                  aria-pressed={active}
                  className={`h-8 px-3 rounded-lg border text-xs transition-colors duration-150 whitespace-nowrap shrink-0 flex items-center gap-2 ${
                    active
                      ? 'surface-active border-white/[0.16] font-medium text-[#F4F1EC]'
                      : 'bg-[#1A1918] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC] hover:border-white/[0.14]'
                  }`}
                >
                  <span>{gameName}</span>
                  <span className="font-mono tabular-nums text-xs text-[#75706A]">
                    {count}
                  </span>
                </button>
              );
            })}
          </div>

          <div className="flex flex-wrap items-center gap-2 shrink-0">
            <select
              aria-label="Klasöre göre filtrele"
              value={filter.folder}
              onChange={(e) => onUpdateFilter({ folder: e.target.value })}
              className="h-8 px-3 bg-[#1A1918] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
            >
              <option value="Tümü">Tüm klasörler</option>
              {folders.map((folder) => (
                <option key={folder} value={folder}>
                  {folder}
                </option>
              ))}
            </select>

            <button
              type="button"
              onClick={() => {
                setShowFolderForm((prev) => !prev);
                setFolderError(null);
              }}
              aria-expanded={showFolderForm}
              className="h-8 px-3 bg-[#1A1918] hover:bg-[#222120] border border-white/[0.08] rounded-lg text-xs font-medium text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap shrink-0"
            >
              Yeni klasör
            </button>

            <select
              aria-label="Sıralama ölçütü"
              value={filter.sortBy}
              onChange={(e) =>
                onUpdateFilter({ sortBy: e.target.value as ClipSortBy })
              }
              className="h-8 px-3 bg-[#1A1918] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
            >
              <option value="newest">En yeni</option>
              <option value="duration">En uzun süre</option>
              <option value="size">Dosya boyutu</option>
            </select>
          </div>
        </div>

        {showFolderForm && (
          <form
            onSubmit={handleFolderSubmit}
            className="p-4 bg-[#1A1918] border border-white/[0.12] rounded-xl flex flex-col sm:flex-row sm:items-center gap-3"
          >
            <label
              htmlFor="new-folder-name"
              className="text-xs font-medium text-[#F4F1EC] whitespace-nowrap"
            >
              Klasör adı
            </label>
            <input
              id="new-folder-name"
              type="text"
              value={newFolderInput}
              onChange={(e) => {
                setNewFolderInput(e.target.value);
                if (folderError) setFolderError(null);
              }}
              placeholder="Turnuva maçları"
              className="flex-1 h-8 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
            />
            <div className="flex items-center gap-2 shrink-0">
              <button
                type="submit"
                className="h-8 px-3 rounded-lg bg-[#C86850] hover:bg-[#D4745C] text-[#131312] text-xs font-medium whitespace-nowrap"
              >
                Oluştur
              </button>
              <button
                type="button"
                onClick={() => {
                  setShowFolderForm(false);
                  setFolderError(null);
                }}
                className="h-8 px-3 rounded-lg border border-white/[0.08] text-xs text-[#A6A19B] hover:text-[#F4F1EC]"
              >
                İptal
              </button>
            </div>
            {folderError && (
              <p role="alert" className="text-xs text-[#E07A70]">
                {folderError}
              </p>
            )}
          </form>
        )}
      </div>

      {/* Populated Day-Grouped Grid/List (Medal Library style) vs Metric-Sorted vs Empty State */}
      {filteredClips.length > 0 ? (
        filter.sortBy === 'newest' ? (
          <div className="space-y-8">
            {groupClipsByDaySection(filteredClips).map((group) => (
              <section key={group.dayKey} className="space-y-3">
                <div className="flex items-baseline justify-between gap-3 border-b border-white/[0.06] pb-2">
                  <div className="flex items-baseline gap-2 min-w-0">
                    <h2 className="text-sm font-medium text-[#F4F1EC] whitespace-nowrap">
                      {group.dayLabel}
                    </h2>
                    <span className="text-xs text-[#75706A] truncate">
                      {group.gamesSummary}
                    </span>
                  </div>
                  <span className="text-xs font-mono tabular-nums text-[#75706A] shrink-0">
                    {group.clips.length} kayıt
                  </span>
                </div>

                <div
                  className={
                    layoutMode === 'grid'
                      ? 'grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-6'
                      : 'space-y-3'
                  }
                >
                  {group.clips.map((clip) => (
                    <ClipCard
                      key={clip.id}
                      clip={clip}
                      layoutMode={layoutMode}
                      onOpenEditor={onOpenEditor}
                      onToggleFavorite={onToggleFavorite}
                      onOpenExport={onOpenExport}
                      onDeleteClip={onDeleteClip}
                    />
                  ))}
                </div>
              </section>
            ))}
          </div>
        ) : (
          <div
            className={
              layoutMode === 'grid'
                ? 'grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-6'
                : 'space-y-3'
            }
          >
            {filteredClips.map((clip) => (
              <ClipCard
                key={clip.id}
                clip={clip}
                layoutMode={layoutMode}
                onOpenEditor={onOpenEditor}
                onToggleFavorite={onToggleFavorite}
                onOpenExport={onOpenExport}
                onDeleteClip={onDeleteClip}
              />
            ))}
          </div>
        )
      ) : (
        <div className="py-16 px-6 bg-[#1A1918] border border-white/[0.08] rounded-xl text-center max-w-md mx-auto space-y-4">
          <h2 className="text-sm font-medium text-[#F4F1EC]">
            Eşleşen kayıt bulunamadı
          </h2>
          <p className="text-xs text-[#A6A19B] leading-relaxed">
            {clips.length === 0
              ? 'Galeride henüz kayıt yok; üst çubuktaki kısayol düğmesiyle ilk klibi kaydedin'
              : 'Seçili arama veya klasör filtresiyle eşleşen bir kayıt yok'}
          </p>
          <div className="flex items-center justify-center gap-3 pt-1">
            {clips.length > 0 ? (
              <button
                type="button"
                onClick={onResetFilter}
                className="h-9 px-4 rounded-lg bg-[#C86850] hover:bg-[#D4745C] text-[#131312] text-xs font-medium"
              >
                Filtreleri sıfırla
              </button>
            ) : (
              <button
                type="button"
                onClick={onQuickSaveBuffer}
                className="h-9 px-4 rounded-lg bg-[#C86850] hover:bg-[#D4745C] text-[#131312] text-xs font-medium"
              >
                Son {formatBufferDurationLabel(settings.replayBufferSec, true)} kliple
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
