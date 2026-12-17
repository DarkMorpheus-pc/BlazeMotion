import React, { useEffect, useRef, useState } from 'react';
import {
  ArrowLeft,
  Check,
  Film,
  Pause,
  Play,
  RotateCcw,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react';
import {
  AspectMode,
  AudioTrackMix,
  ClipBookmark,
  GameClip,
} from '../types/clip';
import { formatTimecode, validateTrimRange } from '../utils/clipLogic';

interface EditorViewProps {
  clip: GameClip | null;
  allClips: GameClip[];
  folders: string[];
  onSelectClip: (clipId: string) => void;
  onBackToLibrary: () => void;
  onSaveClipEdits: (updatedClip: GameClip) => void;
  onOpenExport: (clip: GameClip) => void;
}

export const EditorView: React.FC<EditorViewProps> = ({
  clip,
  allClips,
  folders,
  onSelectClip,
  onBackToLibrary,
  onSaveClipEdits,
  onOpenExport,
}) => {
  const [title, setTitle] = useState('');
  const [folder, setFolder] = useState('');
  const [trimStart, setTrimStart] = useState(0);
  const [trimEnd, setTrimEnd] = useState(30);
  const [playhead, setPlayhead] = useState(0);
  const [isPlaying, setIsPlaying] = useState(false);
  const [playbackSpeed, setPlaybackSpeed] = useState<0.5 | 1 | 1.5 | 2>(1);
  const [aspectMode, setAspectMode] = useState<AspectMode>('16:9');
  const [overlayCaption, setOverlayCaption] = useState('');
  const [audioTracks, setAudioTracks] = useState<AudioTrackMix[]>([]);
  const [bookmarks, setBookmarks] = useState<ClipBookmark[]>([]);
  const [newBookmarkLabel, setNewBookmarkLabel] = useState('');
  const [savedNotice, setSavedNotice] = useState(false);
  const [imgFailed, setImgFailed] = useState(false);

  const videoRef = useRef<HTMLVideoElement | null>(null);

  useEffect(() => {
    if (!clip) return;
    setTitle(clip.title);
    setFolder(clip.folder);
    setTrimStart(clip.trimStartSec);
    setTrimEnd(clip.trimEndSec);
    setPlayhead(clip.trimStartSec);
    setIsPlaying(false);
    setPlaybackSpeed(clip.playbackSpeed);
    setAspectMode(clip.aspectMode);
    setOverlayCaption(clip.overlayCaption);
    setAudioTracks(clip.audioTracks.map((t) => ({ ...t })));
    setBookmarks(clip.bookmarks.map((b) => ({ ...b })));
    setImgFailed(false);
    setSavedNotice(false);
  }, [clip?.id]);

  useEffect(() => {
    if (!isPlaying || !clip) return;
    const vid = videoRef.current;
    if (vid && clip.videoBlobUrl) {
      vid.playbackRate = playbackSpeed;
      if (vid.currentTime < trimStart || vid.currentTime >= trimEnd) {
        vid.currentTime = trimStart;
      }
      vid.play().catch(() => setIsPlaying(false));
      const onTime = () => {
        const t = Math.round(vid.currentTime * 10) / 10;
        if (t >= trimEnd) {
          vid.pause();
          vid.currentTime = trimStart;
          setPlayhead(trimStart);
          setIsPlaying(false);
        } else {
          setPlayhead(t);
        }
      };
      const onEnded = () => {
        setIsPlaying(false);
        setPlayhead(trimStart);
      };
      vid.addEventListener('timeupdate', onTime);
      vid.addEventListener('ended', onEnded);
      return () => {
        vid.removeEventListener('timeupdate', onTime);
        vid.removeEventListener('ended', onEnded);
      };
    }
    return;
  }, [isPlaying, playbackSpeed, trimStart, trimEnd, clip?.id, clip?.videoBlobUrl]);

  if (!clip) {
    return (
      <div className="p-8 max-w-md mx-auto text-center space-y-4">
        <h1 className="text-base font-medium text-[#F4F1EC]">
          Düzenlenecek kayıt seçilmedi
        </h1>
        <p className="text-xs text-[#A6A19B]">
          Galeriden bir klip seçerek zaman çizelgesini ve ses kanallarını açın
        </p>
        <button
          type="button"
          onClick={onBackToLibrary}
          className="h-9 px-4 rounded-lg bg-[#C86850] text-[#131312] text-xs font-medium"
        >
          Galeriye dön
        </button>
      </div>
    );
  }

  const trimmedDuration = Math.max(
    1,
    Math.round((trimEnd - trimStart) * 10) / 10
  );

  const handleTrimStartChange = (nextStart: number) => {
    const validated = validateTrimRange(nextStart, trimEnd, clip.durationSec, 2);
    setTrimStart(validated.trimStartSec);
    setTrimEnd(validated.trimEndSec);
    if (playhead < validated.trimStartSec) {
      setPlayhead(validated.trimStartSec);
    }
  };

  const handleTrimEndChange = (nextEnd: number) => {
    const validated = validateTrimRange(trimStart, nextEnd, clip.durationSec, 2);
    setTrimStart(validated.trimStartSec);
    setTrimEnd(validated.trimEndSec);
    if (playhead > validated.trimEndSec) {
      setPlayhead(validated.trimEndSec);
    }
  };

  const handleTogglePlay = () => {
    if (!isPlaying && playhead >= trimEnd) {
      setPlayhead(trimStart);
    }
    if (isPlaying && videoRef.current) {
      videoRef.current.pause();
    }
    setIsPlaying((p) => !p);
  };

  const handleTrackVolume = (trackId: AudioTrackMix['id'], volume: number) => {
    setAudioTracks((prev) =>
      prev.map((t) =>
        t.id === trackId
          ? { ...t, volume, muted: volume === 0 ? true : t.muted }
          : t
      )
    );
  };

  const handleTrackMute = (trackId: AudioTrackMix['id']) => {
    setAudioTracks((prev) =>
      prev.map((t) => (t.id === trackId ? { ...t, muted: !t.muted } : t))
    );
  };

  const handleAddBookmarkAtPlayhead = (e: React.FormEvent) => {
    e.preventDefault();
    const label =
      newBookmarkLabel.trim() || `İşaret ${formatTimecode(playhead)}`;
    const created: ClipBookmark = {
      id: `bm-${Date.now()}`,
      timeSec: Math.round(playhead * 10) / 10,
      label,
      kind: 'manual',
    };
    setBookmarks((prev) =>
      [...prev, created].sort((a, b) => a.timeSec - b.timeSec)
    );
    setNewBookmarkLabel('');
  };

  const handleRemoveBookmark = (bookmarkId: string) => {
    setBookmarks((prev) => prev.filter((b) => b.id !== bookmarkId));
  };

  const buildUpdatedClip = (): GameClip => {
    const ratio = trimmedDuration / Math.max(1, clip.durationSec);
    const estimatedMB = Math.max(
      2.4,
      Math.round(clip.sizeMB * ratio * 10) / 10
    );
    return {
      ...clip,
      title: title.trim() || clip.title,
      folder,
      trimStartSec: trimStart,
      trimEndSec: trimEnd,
      playbackSpeed,
      aspectMode,
      overlayCaption: overlayCaption.trim(),
      audioTracks,
      bookmarks,
      sizeMB: estimatedMB,
      isEdited: true,
    };
  };

  const handleSave = () => {
    const updated = buildUpdatedClip();
    onSaveClipEdits(updated);
    setSavedNotice(true);
    setTimeout(() => setSavedNotice(false), 2500);
  };

  const handleSaveAndExport = () => {
    const updated = buildUpdatedClip();
    onSaveClipEdits(updated);
    onOpenExport(updated);
  };

  return (
    <div className="p-6 max-w-[1440px] mx-auto space-y-6">
      {/* Studio Toolbar */}
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-4 pb-4 border-b border-white/[0.08]">
        <div className="flex items-center gap-3 min-w-0">
          <button
            type="button"
            onClick={onBackToLibrary}
            className="h-8 px-3 rounded-lg bg-[#1A1918] hover:bg-[#222120] border border-white/[0.08] text-xs font-medium text-[#F4F1EC] flex items-center gap-2 transition-colors duration-150 shrink-0"
          >
            <ArrowLeft className="w-4 h-4 text-[#A6A19B]" strokeWidth={1.5} />
            <span>Galeri</span>
          </button>

          <select
            aria-label="Düzenlenecek klibi değiştir"
            value={clip.id}
            onChange={(e) => onSelectClip(e.target.value)}
            className="h-8 px-3 bg-[#1A1918] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] max-w-xs truncate focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
          >
            {allClips.map((c) => (
              <option key={c.id} value={c.id}>
                {c.game} — {c.title}
              </option>
            ))}
          </select>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          {savedNotice && (
            <span
              role="status"
              className="text-xs text-[#7D9B80] flex items-center gap-1.5 font-medium mr-1"
            >
              <Check className="w-4 h-4" strokeWidth={1.5} />
              <span>Kaydedildi</span>
            </span>
          )}
          <button
            type="button"
            onClick={handleSave}
            className="h-9 px-3.5 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs font-medium text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap shrink-0"
          >
            Kaydet
          </button>
          <button
            type="button"
            onClick={handleSaveAndExport}
            className="h-9 px-4 rounded-lg bg-[#C86850] hover:bg-[#D4745C] text-[#131312] text-xs font-medium transition-colors duration-150 whitespace-nowrap shrink-0"
          >
            Dışa aktar
          </button>
        </div>
      </div>

      {/* Upper Split: Video Stage + Properties Inspector */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-stretch">
        {/* Video / Frame Preview Stage */}
        <div className="lg:col-span-8 bg-[#1A1918] border border-white/[0.08] rounded-xl overflow-hidden flex flex-col justify-between">
          <div className="relative aspect-video bg-[#0E0D0C] flex items-center justify-center overflow-hidden">
            {aspectMode === '9:16' && !imgFailed && !clip.videoBlobUrl && (
              <img
                src={clip.thumbnailUrl}
                alt=""
                aria-hidden="true"
                referrerPolicy="no-referrer"
                className="absolute inset-0 w-full h-full object-cover opacity-25 blur-xl scale-110 pointer-events-none"
              />
            )}

            <div
              className={`relative overflow-hidden ${
                aspectMode === '9:16'
                  ? 'h-full aspect-[9/16] border-x border-white/[0.18]'
                  : 'w-full h-full'
              }`}
            >
              {clip.videoBlobUrl ? (
                <video
                  ref={videoRef}
                  src={clip.videoBlobUrl}
                  muted={audioTracks[0]?.muted}
                  className="w-full h-full object-cover"
                />
              ) : !imgFailed ? (
                <img
                  src={clip.thumbnailUrl}
                  alt={`${clip.game} önizleme karesi`}
                  referrerPolicy="no-referrer"
                  onError={() => setImgFailed(true)}
                  className="w-full h-full object-cover"
                />
              ) : (
                <div className="w-full h-full flex flex-col items-center justify-center bg-[#1A1918] text-[#A6A19B]">
                  <Film className="w-8 h-8 mb-2" strokeWidth={1.5} />
                  <span className="text-sm font-medium text-[#F4F1EC]">
                    {clip.game}
                  </span>
                </div>
              )}

              {overlayCaption.trim().length > 0 && (
                <div className="absolute bottom-10 inset-x-4 text-center pointer-events-none">
                  <span className="inline-block px-3.5 py-1.5 rounded-lg bg-[#131312]/90 border border-white/[0.14] text-[#F4F1EC] font-medium text-sm sm:text-base tracking-tight">
                    {overlayCaption}
                  </span>
                </div>
              )}

              <div className="absolute top-3 left-3 px-2.5 py-1 rounded-md bg-[#131312]/85 text-xs font-mono tabular-nums text-[#F4F1EC]">
                {formatTimecode(playhead, true)} /{' '}
                {formatTimecode(clip.durationSec, true)} · {playbackSpeed}x ·{' '}
                {aspectMode}
              </div>
            </div>
          </div>

          {/* Transport Control Bar */}
          <div className="px-4 py-3 border-t border-white/[0.08] bg-[#161514] flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={handleTogglePlay}
                aria-label={isPlaying ? 'Önizlemeyi duraklat' : 'Önizlemeyi oynat'}
                className="h-8 px-3.5 rounded-lg bg-[#C86850] hover:bg-[#D4745C] text-[#131312] text-xs font-medium flex items-center gap-1.5 transition-colors duration-150"
              >
                {isPlaying ? (
                  <>
                    <Pause className="w-4 h-4 fill-current" strokeWidth={1.5} />
                    <span>Duraklat</span>
                  </>
                ) : (
                  <>
                    <Play className="w-4 h-4 fill-current" strokeWidth={1.5} />
                    <span>Oynat</span>
                  </>
                )}
              </button>

              <button
                type="button"
                onClick={() => handleTrimStartChange(playhead)}
                className="h-8 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap"
              >
                Başlangıç seç
              </button>

              <button
                type="button"
                onClick={() => handleTrimEndChange(playhead)}
                className="h-8 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap"
              >
                Bitiş seç
              </button>

              <button
                type="button"
                onClick={() => {
                  setTrimStart(0);
                  setTrimEnd(clip.durationSec);
                  setPlayhead(0);
                }}
                aria-label="Kesim aralığını sıfırla"
                className="h-8 w-8 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
              >
                <RotateCcw className="w-4 h-4" strokeWidth={1.5} />
              </button>
            </div>

            <div className="text-xs font-mono tabular-nums text-[#A6A19B]">
              Seçili süre:{' '}
              <span className="text-[#DE836C] font-medium">
                {formatTimecode(trimmedDuration, true)}
              </span>{' '}
              ({formatTimecode(trimStart, true)} – {formatTimecode(trimEnd, true)})
            </div>
          </div>
        </div>

        {/* Right Inspector */}
        <div className="lg:col-span-4 bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 flex flex-col justify-between space-y-5">
          <div className="space-y-4">
            <h2 className="text-sm font-medium text-[#F4F1EC]">
              Klip özellikleri
            </h2>

            <div className="space-y-1">
              <label
                htmlFor="editor-clip-title"
                className="block text-xs text-[#A6A19B]"
              >
                Başlık
              </label>
              <input
                id="editor-clip-title"
                type="text"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
              />
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1">
                <label
                  htmlFor="editor-clip-folder"
                  className="block text-xs text-[#A6A19B]"
                >
                  Klasör
                </label>
                <select
                  id="editor-clip-folder"
                  value={folder}
                  onChange={(e) => setFolder(e.target.value)}
                  className="w-full h-9 px-2.5 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
                >
                  {folders.map((f) => (
                    <option key={f} value={f}>
                      {f}
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-1">
                <span className="block text-xs text-[#A6A19B]">Hız</span>
                <div
                  role="group"
                  aria-label="Oynatma hızı"
                  className="grid grid-cols-4 gap-1 p-1 bg-[#131312] border border-white/[0.08] rounded-lg h-9"
                >
                  {([0.5, 1, 1.5, 2] as const).map((spd) => (
                    <button
                      key={spd}
                      type="button"
                      onClick={() => setPlaybackSpeed(spd)}
                      aria-pressed={playbackSpeed === spd}
                      className={`rounded-[5px] text-xs font-mono tabular-nums transition-colors duration-150 ${
                        playbackSpeed === spd
                          ? 'surface-active font-medium text-[#F4F1EC]'
                          : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                      }`}
                    >
                      {spd}x
                    </button>
                  ))}
                </div>
              </div>
            </div>

            {/* Aspect Ratio Segmented Switch */}
            <div className="space-y-1">
              <span className="block text-xs text-[#A6A19B]">
                Çerçeve oranı
              </span>
              <div className="grid grid-cols-2 gap-1 p-1 bg-[#131312] border border-white/[0.08] rounded-lg h-9">
                <button
                  type="button"
                  onClick={() => setAspectMode('16:9')}
                  aria-pressed={aspectMode === '16:9'}
                  className={`rounded-[5px] text-xs transition-colors duration-150 whitespace-nowrap ${
                    aspectMode === '16:9'
                      ? 'surface-active font-medium text-[#F4F1EC]'
                      : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                  }`}
                >
                  16:9 yatay
                </button>
                <button
                  type="button"
                  onClick={() => setAspectMode('9:16')}
                  aria-pressed={aspectMode === '9:16'}
                  className={`rounded-[5px] text-xs transition-colors duration-150 whitespace-nowrap ${
                    aspectMode === '9:16'
                      ? 'surface-active font-medium text-[#F4F1EC]'
                      : 'text-[#A6A19B] hover:text-[#F4F1EC]'
                  }`}
                >
                  9:16 dikey
                </button>
              </div>
            </div>

            {/* Overlay Text Caption */}
            <div className="space-y-1">
              <label
                htmlFor="editor-overlay-caption"
                className="block text-xs text-[#A6A19B]"
              >
                Ekran üstü yazı
              </label>
              <input
                id="editor-overlay-caption"
                type="text"
                placeholder="1v4 son saniye imha"
                value={overlayCaption}
                onChange={(e) => setOverlayCaption(e.target.value)}
                className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] placeholder:text-[#75706A] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
              />
            </div>
          </div>

          {/* Add Event Bookmark Form */}
          <form
            onSubmit={handleAddBookmarkAtPlayhead}
            className="pt-4 border-t border-white/[0.08] space-y-2"
          >
            <label
              htmlFor="new-bookmark-label"
              className="block text-xs font-medium text-[#F4F1EC]"
            >
              {formatTimecode(playhead, true)} konumuna işaret ekle
            </label>
            <div className="flex items-center gap-2">
              <input
                id="new-bookmark-label"
                type="text"
                placeholder="AWP çift skor"
                value={newBookmarkLabel}
                onChange={(e) => setNewBookmarkLabel(e.target.value)}
                className="flex-1 h-8 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] placeholder:text-[#75706A] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
              />
              <button
                type="submit"
                className="h-8 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs font-medium text-[#F4F1EC] transition-colors duration-150 whitespace-nowrap shrink-0"
              >
                Ekle
              </button>
            </div>
          </form>
        </div>
      </div>

      {/* Multi-Track Non-Destructive Timeline & Hairline-Separated PipeWire Audio Channels */}
      <section
        aria-label="Çok kanallı zaman çizelgesi ve PipeWire ses mikseri"
        className="bg-[#1A1918] border border-white/[0.08] rounded-xl overflow-hidden"
      >
        <div className="px-5 py-4 border-b border-white/[0.08] flex flex-col sm:flex-row sm:items-baseline justify-between gap-2">
          <h2 className="text-sm font-medium text-[#F4F1EC]">
            Zaman çizelgesi ve ses kanalları
          </h2>
          <div className="text-xs text-[#75706A] font-mono tabular-nums">
            {clip.resolution} · {clip.fps} FPS · {clip.encoder}
          </div>
        </div>

        <div className="p-5 space-y-4 border-b border-white/[0.08]">
          {bookmarks.length > 0 && (
            <div className="flex items-center flex-wrap gap-2">
              <span className="text-xs text-[#75706A]">İşaretler</span>
              {bookmarks.map((bm) => (
                <div
                  key={bm.id}
                  className="inline-flex items-center rounded-md bg-[#222120] border border-white/[0.08] text-xs"
                >
                  <button
                    type="button"
                    onClick={() => setPlayhead(bm.timeSec)}
                    className="px-2.5 py-1 text-[#F4F1EC] hover:text-[#DE836C] flex items-center gap-1.5 transition-colors duration-150"
                  >
                    <span className="font-mono tabular-nums text-[#A6A19B]">
                      {formatTimecode(bm.timeSec)}
                    </span>
                    <span>{bm.label}</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => handleRemoveBookmark(bm.id)}
                    aria-label={`${bm.label} yer imini kaldır`}
                    className="px-1.5 py-1 text-[#75706A] hover:text-[#E07A70] border-l border-white/[0.08]"
                  >
                    <X className="w-3.5 h-3.5" strokeWidth={1.5} />
                  </button>
                </div>
              ))}
            </div>
          )}

          {/* Visual Trim Bar */}
          <div className="relative h-8 bg-[#131312] rounded-lg overflow-hidden border border-white/[0.08]">
            <div
              className="absolute top-0 bottom-0 bg-[#C86850]/25 border-x-2 border-[#C86850]"
              style={{
                left: `${(trimStart / Math.max(1, clip.durationSec)) * 100}%`,
                right: `${
                  100 - (trimEnd / Math.max(1, clip.durationSec)) * 100
                }%`,
              }}
            />
            {bookmarks.map((bm) => (
              <span
                key={bm.id}
                title={`${formatTimecode(bm.timeSec)} - ${bm.label}`}
                className="absolute top-0 bottom-0 w-0.5 bg-[#C99E67]"
                style={{
                  left: `${(bm.timeSec / Math.max(1, clip.durationSec)) * 100}%`,
                }}
              />
            ))}
            <div
              className="absolute top-0 bottom-0 w-0.5 bg-[#F4F1EC]"
              style={{
                left: `${(playhead / Math.max(1, clip.durationSec)) * 100}%`,
              }}
            />
          </div>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
            <div>
              <div className="flex justify-between text-xs mb-1">
                <label htmlFor="playhead-slider" className="text-[#A6A19B]">
                  Oynatma konumu
                </label>
                <span className="font-mono tabular-nums text-[#F4F1EC]">
                  {formatTimecode(playhead, true)}
                </span>
              </div>
              <input
                id="playhead-slider"
                type="range"
                min={0}
                max={clip.durationSec}
                step={0.1}
                value={playhead}
                onChange={(e) => setPlayhead(Number(e.target.value))}
                className="w-full accent-[#F4F1EC]"
              />
            </div>

            <div>
              <div className="flex justify-between text-xs mb-1">
                <label htmlFor="trim-start-slider" className="text-[#A6A19B]">
                  Kesim başlangıcı
                </label>
                <span className="font-mono tabular-nums text-[#DE836C]">
                  {formatTimecode(trimStart, true)}
                </span>
              </div>
              <input
                id="trim-start-slider"
                type="range"
                min={0}
                max={clip.durationSec}
                step={0.5}
                value={trimStart}
                onChange={(e) => handleTrimStartChange(Number(e.target.value))}
                className="w-full accent-[#C86850]"
              />
            </div>

            <div>
              <div className="flex justify-between text-xs mb-1">
                <label htmlFor="trim-end-slider" className="text-[#A6A19B]">
                  Kesim bitişi
                </label>
                <span className="font-mono tabular-nums text-[#DE836C]">
                  {formatTimecode(trimEnd, true)}
                </span>
              </div>
              <input
                id="trim-end-slider"
                type="range"
                min={0}
                max={clip.durationSec}
                step={0.5}
                value={trimEnd}
                onChange={(e) => handleTrimEndChange(Number(e.target.value))}
                className="w-full accent-[#C86850]"
              />
            </div>
          </div>
        </div>

        {/* Hairline-divided PipeWire Audio Tracks (no cards-within-cards) */}
        <div className="divide-y divide-white/[0.06]">
          {audioTracks.map((track) => {
            return (
              <div
                key={track.id}
                className="px-5 py-3.5 grid grid-cols-1 lg:grid-cols-12 gap-4 items-center"
              >
                <div className="lg:col-span-4 flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <div className="text-xs font-medium text-[#F4F1EC] truncate">
                      {track.label}
                    </div>
                    <div className="text-xs font-mono text-[#75706A] truncate">
                      {track.pipewireNode}
                    </div>
                  </div>

                  <div className="flex items-center gap-2 shrink-0">
                    <button
                      type="button"
                      onClick={() => handleTrackMute(track.id)}
                      aria-label={
                        track.muted
                          ? `${track.label} kanalının sesini aç`
                          : `${track.label} kanalını sustur`
                      }
                      aria-pressed={track.muted}
                      className={`h-8 w-8 rounded-lg border flex items-center justify-center transition-colors duration-150 ${
                        track.muted
                          ? 'bg-[#361D1A] border-[#C75C52]/50 text-[#F4D9D6]'
                          : 'bg-[#222120] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC]'
                      }`}
                    >
                      {track.muted ? (
                        <VolumeX className="w-4 h-4" strokeWidth={1.5} />
                      ) : (
                        <Volume2 className="w-4 h-4" strokeWidth={1.5} />
                      )}
                    </button>

                    <input
                      type="range"
                      aria-label={`${track.label} ses seviyesi`}
                      min={0}
                      max={150}
                      step={5}
                      value={track.muted ? 0 : track.volume}
                      onChange={(e) =>
                        handleTrackVolume(track.id, Number(e.target.value))
                      }
                      className="w-20 accent-[#C86850]"
                    />
                    <span className="w-11 text-right text-xs font-mono tabular-nums text-[#A6A19B]">
                      {track.muted ? 'Kapalı' : `%${track.volume}`}
                    </span>
                  </div>
                </div>

                <div className="lg:col-span-8 h-8 px-2 bg-[#131312] border border-white/[0.06] rounded-lg flex items-center gap-1 overflow-hidden">
                  {track.peaks.map((peak, idx) => {
                    const barTime =
                      ((idx + 0.5) / track.peaks.length) * clip.durationSec;
                    const insideTrim =
                      barTime >= trimStart && barTime <= trimEnd;
                    const scaledHeight = Math.max(
                      12,
                      Math.min(100, Math.round(peak * (track.volume / 100) * 88))
                    );

                    return (
                      <div
                        key={idx}
                        className={`flex-1 rounded-[2px] transition-opacity duration-150 ${
                          track.muted || !insideTrim
                            ? 'bg-[#3A3835] opacity-35'
                            : track.id === 'game'
                            ? 'bg-[#C86850]'
                            : track.id === 'mic'
                            ? 'bg-[#7D9B80]'
                            : 'bg-[#789499]'
                        }`}
                        style={{ height: `${scaledHeight}%` }}
                      />
                    );
                  })}
                </div>
              </div>
            );
          })}
        </div>
      </section>
    </div>
  );
};
