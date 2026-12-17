import React, { useEffect, useState } from 'react';
import { Check, Copy, Loader2, X } from 'lucide-react';
import { DaemonExportResult } from '../api/daemonClient';
import { EXPORT_PRESETS } from '../data/initialData';
import { ExportPreset, GameClip } from '../types/clip';
import {
  calculateTargetExportBitrateKbps,
  formatTimecode,
} from '../utils/clipLogic';

interface ExportModalProps {
  clip: GameClip | null;
  isInGame: boolean;
  onClose: () => void;
  onConfirmExport: (
    clipId: string,
    preset: ExportPreset
  ) => Promise<DaemonExportResult>;
}

export const ExportModal: React.FC<ExportModalProps> = ({
  clip,
  isInGame,
  onClose,
  onConfirmExport,
}) => {
  const [selectedPresetId, setSelectedPresetId] =
    useState<ExportPreset['id']>('lossless-mkv');
  const [copiedPath, setCopiedPath] = useState(false);
  const [isExporting, setIsExporting] = useState(false);
  const [exportError, setExportError] = useState<string | null>(null);
  const [exportResult, setExportResult] = useState<DaemonExportResult | null>(null);

  useEffect(() => {
    setExportError(null);
    setExportResult(null);
    setIsExporting(false);
    setCopiedPath(false);
  }, [clip?.id]);

  if (!clip) return null;

  const trimmedDuration = Math.max(1, clip.trimEndSec - clip.trimStartSec);
  const activePreset =
    EXPORT_PRESETS.find((p) => p.id === selectedPresetId) ?? EXPORT_PRESETS[0];

  const bitrateCalc = activePreset.targetSizeMB
    ? calculateTargetExportBitrateKbps(activePreset.targetSizeMB, trimmedDuration, 160)
    : {
        videoBitrateKbps: Math.round(
          (clip.sizeMB * 8000) / Math.max(1, clip.durationSec)
        ),
        estimatedFinalMB:
          Math.round(
            (trimmedDuration / Math.max(1, clip.durationSec)) * clip.sizeMB * 10
          ) / 10,
        qualityTier: 'Yüksek' as const,
      };

  const presetSuffix: Record<ExportPreset['id'], string> = {
    'discord-10': 'discord10',
    'discord-25': 'discord25',
    'shorts-vertical': 'shorts9x16',
    'lossless-mkv': 'lossless',
  };

  const ffmpegPreview = activePreset.targetSizeMB
    ? `nice -n 19 ffmpeg -ss ${clip.trimStartSec.toFixed(2)} -to ${clip.trimEndSec.toFixed(2)} -i "${clip.localFilePath}" -c:v hevc_vaapi -b:v ${bitrateCalc.videoBitrateKbps}k -c:a aac -b:a 160k exports/${clip.id}_${presetSuffix[activePreset.id]}.mp4`
    : `nice -n 19 ffmpeg -ss ${clip.trimStartSec.toFixed(2)} -to ${clip.trimEndSec.toFixed(2)} -i "${clip.localFilePath}" -map 0 -c copy exports/${clip.id}_lossless.mkv`;

  const handleCopyPath = async () => {
    const target = exportResult?.output_path ?? clip.localFilePath;
    try {
      await navigator.clipboard.writeText(target);
    } catch {
      // Clipboard fallback ignored in restricted frames
    }
    setCopiedPath(true);
    setTimeout(() => setCopiedPath(false), 2000);
  };

  const handleRunExport = async () => {
    setExportError(null);
    setExportResult(null);
    setIsExporting(true);
    try {
      const res = await onConfirmExport(clip.id, activePreset);
      setExportResult(res);
    } catch (err) {
      setExportError(String((err as Error)?.message ?? err));
    } finally {
      setIsExporting(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="export-modal-title"
      className="fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4"
    >
      <div className="w-full max-w-xl bg-[#1A1918] border border-white/[0.14] rounded-2xl overflow-hidden shadow-2xl">
        <div className="px-6 py-4 border-b border-white/[0.08] flex items-center justify-between">
          <div>
            <h2
              id="export-modal-title"
              className="text-base font-medium text-[#F4F1EC]"
            >
              Dışa aktar (gerçek ffmpeg)
            </h2>
            <p className="text-xs text-[#A6A19B] mt-0.5 truncate max-w-md">
              {clip.title} · {formatTimecode(trimmedDuration)} seçili aralık
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Dışa aktarma penceresini kapat"
            className="h-8 w-8 rounded-lg text-[#A6A19B] hover:text-[#F4F1EC] hover:bg-[#222120] flex items-center justify-center transition-colors duration-150"
          >
            <X className="w-4 h-4" strokeWidth={1.5} />
          </button>
        </div>

        <div className="p-6 space-y-5">
          {isInGame && (
            <div className="p-3 rounded-lg bg-[#2B2316] border border-[#C99E67]/40 text-xs text-[#EBD2AD]">
              Oyun oturumu açık olduğu için FPS koruması gereği dışa aktarma kilitlidir. Oyundan çıkınca etkinleşir.
            </div>
          )}

          <div className="space-y-2">
            <span className="block text-xs text-[#A6A19B]">Çıktı profili</span>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              {EXPORT_PRESETS.map((preset) => {
                const isSelected = preset.id === selectedPresetId;
                return (
                  <button
                    key={preset.id}
                    type="button"
                    disabled={isExporting}
                    onClick={() => {
                      setSelectedPresetId(preset.id);
                      setExportError(null);
                    }}
                    aria-pressed={isSelected}
                    className={`p-3 rounded-xl border text-left transition-colors duration-150 ${
                      isSelected
                        ? 'surface-active border-[#C86850]/60 text-[#F4F1EC]'
                        : 'bg-[#131312] border-white/[0.08] text-[#A6A19B] hover:border-white/[0.16]'
                    }`}
                  >
                    <div className="text-xs font-medium text-[#F4F1EC]">
                      {preset.label}
                    </div>
                    <div className="text-xs text-[#75706A] mt-1 leading-snug">
                      {preset.subtitle}
                    </div>
                  </button>
                );
              })}
            </div>
          </div>

          <div className="grid grid-cols-3 gap-4 py-3 px-4 rounded-xl bg-[#131312] border border-white/[0.08]">
            <div>
              <div className="text-xs text-[#75706A]">Video bit hızı</div>
              <div className="text-sm font-mono tabular-nums font-medium text-[#F4F1EC] mt-0.5">
                {bitrateCalc.videoBitrateKbps} kbps
              </div>
            </div>
            <div>
              <div className="text-xs text-[#75706A]">Tahmini boyut</div>
              <div className="text-sm font-mono tabular-nums font-medium text-[#DE836C] mt-0.5">
                {bitrateCalc.estimatedFinalMB} MB
              </div>
            </div>
            <div>
              <div className="text-xs text-[#75706A]">Konteyner</div>
              <div className="text-sm font-normal text-[#F4F1EC] mt-0.5">
                {activePreset.container}
              </div>
            </div>
          </div>

          {exportError && (
            <div
              role="alert"
              className="p-3 rounded-lg bg-[#361D1A] border border-[#C75C52]/50 text-xs text-[#F4D9D6] break-words"
            >
              {exportError}
            </div>
          )}

          {exportResult && (
            <div
              role="status"
              className="p-3 rounded-lg bg-[#1C2A20] border border-[#7D9B80]/40 text-xs text-[#DCEAD9] space-y-1"
            >
              <div className="font-medium">
                Dışa aktarma tamamlandı ({(exportResult.size_bytes / (1024 * 1024)).toFixed(1)} MB)
              </div>
              <div className="font-mono text-[11px] break-all">
                {exportResult.output_path}
              </div>
            </div>
          )}

          <div className="space-y-2">
            <div className="flex items-center justify-between text-xs">
              <span className="text-[#A6A19B]">Yerel dosya konumu</span>
              <button
                type="button"
                onClick={handleCopyPath}
                className="text-[#DE836C] hover:text-[#F4F1EC] font-medium flex items-center gap-1.5 transition-colors duration-150"
              >
                {copiedPath ? (
                  <>
                    <Check className="w-4 h-4" strokeWidth={1.5} />
                    <span>Kopyalandı</span>
                  </>
                ) : (
                  <>
                    <Copy className="w-4 h-4" strokeWidth={1.5} />
                    <span>Yolu kopyala</span>
                  </>
                )}
              </button>
            </div>
            <div className="px-3 py-2 rounded-lg bg-[#131312] border border-white/[0.08] font-mono text-xs text-[#A6A19B] truncate">
              {exportResult?.output_path ?? clip.localFilePath}
            </div>
            <div className="px-3 py-2 rounded-lg bg-[#131312] border border-white/[0.08] font-mono text-[11px] text-[#75706A] break-all">
              {ffmpegPreview}
            </div>
          </div>
        </div>

        <div className="px-6 py-4 border-t border-white/[0.08] bg-[#161514] flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="h-9 px-4 rounded-lg border border-white/[0.08] text-xs font-medium text-[#A6A19B] hover:text-[#F4F1EC] hover:bg-[#222120] transition-colors duration-150"
          >
            {exportResult ? 'Kapat' : 'Vazgeç'}
          </button>
          <button
            type="button"
            disabled={isExporting || isInGame}
            onClick={handleRunExport}
            className="h-9 px-4 rounded-lg bg-[#C86850] hover:bg-[#D4745C] disabled:opacity-40 text-[#131312] text-xs font-medium transition-colors duration-150 flex items-center gap-2"
          >
            {isExporting && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
            <span>{isExporting ? 'İşleniyor...' : 'Dışa aktar ve kaydet'}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
