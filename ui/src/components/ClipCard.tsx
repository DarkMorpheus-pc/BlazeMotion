import React, { useState } from 'react';
import {
  Download,
  Film,
  Heart,
  Play,
  Trash2,
} from 'lucide-react';
import { GameClip } from '../types/clip';
import { formatTimecode } from '../utils/clipLogic';

interface ClipCardProps {
  clip: GameClip;
  layoutMode: 'grid' | 'list';
  onOpenEditor: (clipId: string) => void;
  onToggleFavorite: (clipId: string) => void;
  onOpenExport: (clip: GameClip) => void;
  onDeleteClip: (clipId: string) => void;
}

export const ClipCard: React.FC<ClipCardProps> = ({
  clip,
  layoutMode,
  onOpenEditor,
  onToggleFavorite,
  onOpenExport,
  onDeleteClip,
}) => {
  const [imgFailed, setImgFailed] = useState(false);
  const trimmedDuration = Math.max(1, clip.trimEndSec - clip.trimStartSec);

  const originText =
    clip.origin === 'auto'
      ? 'Otomatik yakalama'
      : clip.origin === 'webrtc'
      ? 'Canlı ekran kaydı'
      : clip.origin === 'session'
      ? 'Tam oturum'
      : 'Geriye dönük klip';

  if (layoutMode === 'list') {
    return (
      <article className="bg-[#1A1918] border border-white/[0.08] hover:border-white/[0.16] rounded-xl p-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4 transition-colors duration-150">
        <div className="flex items-center gap-4 min-w-0">
          <button
            type="button"
            onClick={() => onOpenEditor(clip.id)}
            aria-label={`${clip.title} klibini düzenleyicide aç`}
            className="relative w-36 aspect-video rounded-lg overflow-hidden bg-[#222120] shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
          >
            {clip.thumbnailUrl && !imgFailed ? (
              <img
                src={clip.thumbnailUrl}
                alt={`${clip.game} - ${clip.title}`}
                referrerPolicy="no-referrer"
                onError={() => setImgFailed(true)}
                className="w-full h-full object-cover"
              />
            ) : (
              <div className="w-full h-full flex flex-col items-center justify-center bg-[#222120] text-[#A6A19B] p-2">
                <Film className="w-4 h-4 mb-1" strokeWidth={1.5} />
                <span className="text-[11px] truncate max-w-full">{clip.game}</span>
              </div>
            )}
            <div className="absolute inset-0 bg-gradient-to-t from-black/80 via-black/20 to-transparent flex items-end justify-between p-2">
              <Play className="w-3.5 h-3.5 text-[#F4F1EC]" strokeWidth={1.5} />
              <span className="text-[11px] font-mono tabular-nums text-[#F4F1EC]">
                {formatTimecode(trimmedDuration)}
              </span>
            </div>
          </button>

          <div className="min-w-0 space-y-1">
            <div className="text-xs text-[#A6A19B] flex flex-wrap items-center gap-1.5">
              <span className="text-[#DE836C]">{clip.game}</span>
              <span aria-hidden="true">·</span>
              <span>{originText}</span>
              {clip.isEdited && (
                <>
                  <span aria-hidden="true">·</span>
                  <span className="text-[#7D9B80]">Düzenlendi</span>
                </>
              )}
              <span aria-hidden="true">·</span>
              <span>{clip.folder}</span>
            </div>

            <h3 className="text-sm font-medium text-[#F4F1EC] truncate">
              <button
                type="button"
                onClick={() => onOpenEditor(clip.id)}
                className="hover:text-[#DE836C] transition-colors duration-150 text-left focus-visible:outline-none focus-visible:underline"
              >
                {clip.title}
              </button>
            </h3>

            <div className="text-xs text-[#75706A] font-mono tabular-nums flex flex-wrap items-center gap-1.5">
              <span>{clip.resolution}</span>
              <span aria-hidden="true">·</span>
              <span>{clip.fps} FPS</span>
              <span aria-hidden="true">·</span>
              <span>{clip.encoder}</span>
              <span aria-hidden="true">·</span>
              <span>{clip.sizeMB} MB</span>
              <span aria-hidden="true">·</span>
              <span>{clip.relativeTimeLabel}</span>
            </div>
          </div>
        </div>

        <div className="flex items-center gap-2 shrink-0 self-end sm:self-center">
          <button
            type="button"
            onClick={() => onOpenEditor(clip.id)}
            aria-label={`${clip.title} klibini düzenle`}
            className="h-8 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs font-medium text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap shrink-0"
          >
            Düzenle
          </button>
          <button
            type="button"
            onClick={() => onOpenExport(clip)}
            aria-label={`${clip.title} klibini dışa aktar`}
            className="h-8 w-8 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
          >
            <Download className="w-4 h-4" strokeWidth={1.5} />
          </button>
          <button
            type="button"
            onClick={() => onToggleFavorite(clip.id)}
            aria-label={
              clip.favorite
                ? `${clip.title} klibini favorilerden çıkar`
                : `${clip.title} klibini favorilere ekle`
            }
            aria-pressed={clip.favorite}
            className={`h-8 w-8 rounded-lg border flex items-center justify-center transition-colors duration-150 ${
              clip.favorite
                ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                : 'bg-[#222120] hover:bg-[#292826] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC]'
            }`}
          >
            <Heart
              className={`w-4 h-4 ${clip.favorite ? 'fill-[#DE836C]' : ''}`}
              strokeWidth={1.5}
            />
          </button>
          <button
            type="button"
            onClick={() => onDeleteClip(clip.id)}
            aria-label={`${clip.title} klibini sil`}
            className="h-8 w-8 rounded-lg bg-[#222120] hover:bg-[#361D1A] border border-white/[0.08] hover:border-[#C75C52]/50 text-[#A6A19B] hover:text-[#F4D9D6] flex items-center justify-center transition-colors duration-150"
          >
            <Trash2 className="w-4 h-4" strokeWidth={1.5} />
          </button>
        </div>
      </article>
    );
  }

  return (
    <article className="bg-[#1A1918] border border-white/[0.08] hover:border-white/[0.16] rounded-xl overflow-hidden flex flex-col justify-between transition-colors duration-150">
      <div>
        {/* Media Preview Stage (no hover:scale zoom per heydamir/unslop Pass 9) */}
        <div className="relative aspect-video bg-[#222120] overflow-hidden">
          <button
            type="button"
            onClick={() => onOpenEditor(clip.id)}
            aria-label={`${clip.title} klibini düzenleyicide aç`}
            className="w-full h-full block text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-[#C86850]"
          >
            {clip.thumbnailUrl && !imgFailed ? (
              <img
                src={clip.thumbnailUrl}
                alt={`${clip.game} - ${clip.title}`}
                referrerPolicy="no-referrer"
                onError={() => setImgFailed(true)}
                className="w-full h-full object-cover"
              />
            ) : (
              <div className="w-full h-full flex flex-col items-center justify-center bg-[#222120] text-[#A6A19B] p-4">
                <Film className="w-6 h-6 mb-2" strokeWidth={1.5} />
                <span className="text-xs font-medium text-[#F4F1EC]">{clip.game}</span>
              </div>
            )}

            <div className="absolute inset-0 bg-gradient-to-t from-black/85 via-black/25 to-transparent flex flex-col justify-end p-3">
              <div className="w-full h-1 bg-white/20 rounded-full mb-2 relative overflow-hidden">
                <div
                  className="absolute top-0 bottom-0 bg-[#C86850]"
                  style={{
                    left: `${(clip.trimStartSec / Math.max(1, clip.durationSec)) * 100}%`,
                    right: `${
                      100 - (clip.trimEndSec / Math.max(1, clip.durationSec)) * 100
                    }%`,
                  }}
                />
                {clip.bookmarks.map((bm) => (
                  <span
                    key={bm.id}
                    title={bm.label}
                    className="absolute top-0 bottom-0 w-0.5 bg-[#F4F1EC]"
                    style={{
                      left: `${Math.min(
                        98,
                        (bm.timeSec / Math.max(1, clip.durationSec)) * 100
                      )}%`,
                    }}
                  />
                ))}
              </div>

              <div className="flex items-center justify-between text-xs text-[#F4F1EC]">
                <span className="flex items-center gap-1.5">
                  <Play className="w-3.5 h-3.5 fill-[#F4F1EC] text-[#F4F1EC] shrink-0" strokeWidth={1.5} />
                  <span>{clip.bookmarks.length} işaret</span>
                </span>
                <span className="font-mono tabular-nums font-medium">
                  {formatTimecode(trimmedDuration)}
                </span>
              </div>
            </div>
          </button>
        </div>

        {/* Clean Unboxed Metadata & Title */}
        <div className="p-4 space-y-2">
          <div className="flex items-center flex-wrap gap-1.5 text-xs text-[#A6A19B]">
            <span className="text-[#DE836C]">{clip.game}</span>
            <span aria-hidden="true">·</span>
            <span>{originText}</span>
            {clip.isEdited && (
              <>
                <span aria-hidden="true">·</span>
                <span className="text-[#7D9B80]">Düzenlendi</span>
              </>
            )}
          </div>

          <h3 className="text-[15px] font-medium text-[#F4F1EC] leading-snug line-clamp-2">
            <button
              type="button"
              onClick={() => onOpenEditor(clip.id)}
              className="text-left hover:text-[#DE836C] transition-colors duration-150 focus-visible:outline-none focus-visible:underline"
            >
              {clip.title}
            </button>
          </h3>

          <div className="text-xs text-[#75706A] font-mono tabular-nums flex items-center flex-wrap gap-1.5">
            <span className="font-sans text-[#A6A19B]">Cihazda</span>
            <span aria-hidden="true">·</span>
            <span>{clip.sizeMB} MB</span>
            <span aria-hidden="true">·</span>
            <span>{clip.resolution}</span>
            <span aria-hidden="true">·</span>
            <span>{clip.fps} FPS</span>
          </div>

          <div className="text-xs text-[#75706A] flex items-center justify-between">
            <span>{clip.folder}</span>
            <span>{clip.relativeTimeLabel}</span>
          </div>
        </div>
      </div>

      {/* Action Footer: 32px uniform controls on 4px grid */}
      <div className="px-4 py-3 border-t border-white/[0.08] flex items-center justify-between gap-2">
        <button
          type="button"
          onClick={() => onOpenEditor(clip.id)}
          aria-label={`${clip.title} klibini düzenle`}
          className="h-8 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs font-medium text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap shrink-0"
        >
          Düzenle
        </button>

        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => onOpenExport(clip)}
            aria-label={`${clip.title} klibini dışa aktar`}
            className="h-8 w-8 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
          >
            <Download className="w-4 h-4" strokeWidth={1.5} />
          </button>
          <button
            type="button"
            onClick={() => onToggleFavorite(clip.id)}
            aria-label={
              clip.favorite
                ? `${clip.title} klibini favorilerden çıkar`
                : `${clip.title} klibini favorilere ekle`
            }
            aria-pressed={clip.favorite}
            className={`h-8 w-8 rounded-lg border flex items-center justify-center transition-colors duration-150 ${
              clip.favorite
                ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                : 'bg-[#222120] hover:bg-[#292826] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC]'
            }`}
          >
            <Heart
              className={`w-4 h-4 ${clip.favorite ? 'fill-[#DE836C]' : ''}`}
              strokeWidth={1.5}
            />
          </button>
          <button
            type="button"
            onClick={() => onDeleteClip(clip.id)}
            aria-label={`${clip.title} klibini sil`}
            className="h-8 w-8 rounded-lg bg-[#222120] hover:bg-[#361D1A] border border-white/[0.08] hover:border-[#C75C52]/50 text-[#A6A19B] hover:text-[#F4D9D6] flex items-center justify-center transition-colors duration-150"
          >
            <Trash2 className="w-4 h-4" strokeWidth={1.5} />
          </button>
        </div>
      </div>
    </article>
  );
};
