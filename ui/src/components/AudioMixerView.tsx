import React from 'react';
import { RefreshCw } from 'lucide-react';
import { DaemonAudioConfig, DaemonConfig } from '../api/daemonClient';
import { PipeWireAppNode, PipeWireBusTarget } from '../types/clip';

interface AudioMixerViewProps {
  nodes: PipeWireAppNode[];
  daemonOnline: boolean;
  daemonConfig: DaemonConfig | null;
  isRefreshing: boolean;
  onRefreshNodes: () => void;
  onToggleAudioTrack: (track: 'game' | 'mic', enabled: boolean) => void;
  onUpdateAudioConfig: (patch: Partial<DaemonAudioConfig>, toastTitle?: string) => void;
}

const BUS_OPTIONS: { id: PipeWireBusTarget; label: string }[] = [
  { id: 'game', label: 'Kanal 1: oyun sesi' },
  { id: 'mic', label: 'Kanal 2: mikrofon' },
  { id: 'chat', label: 'Kanal 3: sesli sohbet' },
  { id: 'excluded', label: 'Kayıt dışı tut (müzik / tarayıcı)' },
];

export const AudioMixerView: React.FC<AudioMixerViewProps> = ({
  nodes,
  daemonOnline,
  daemonConfig,
  isRefreshing,
  onRefreshNodes,
  onToggleAudioTrack,
  onUpdateAudioConfig,
}) => {
  const gameCount = nodes.filter((n) => n.assignedBus === 'game').length;
  const micCount = nodes.filter((n) => n.assignedBus === 'mic').length;
  const chatCount = nodes.filter((n) => n.assignedBus === 'chat').length;
  const excludedCount = nodes.filter((n) => n.assignedBus === 'excluded').length;

  const gameAudioEnabled = daemonConfig?.audio.game ?? true;
  const micAudioEnabled = daemonConfig?.audio.mic ?? false;
  const gameVolumePct = daemonConfig?.audio.game_volume_pct ?? 100;
  const micVolumePct = daemonConfig?.audio.mic_volume_pct ?? 100;
  const separateTracks = daemonConfig?.audio.separate_tracks ?? false;

  return (
    <div className="p-6 max-w-[1440px] mx-auto space-y-6">
      <div className="pb-5 border-b border-white/[0.08] flex flex-col sm:flex-row sm:items-end justify-between gap-4">
        <div>
          <h1 className="text-xl font-medium tracking-tight text-[#F4F1EC] text-balance">
            PipeWire ses yönlendirici
          </h1>
          <p className="text-[13px] text-[#A6A19B] mt-1">
            Gerçek sistem PipeWire düğümlerini listeler; oyun ve mikrofon izlerini ayrı AAC kanalları olarak kaydeder
          </p>
        </div>

        <button
          type="button"
          disabled={!daemonOnline || isRefreshing}
          onClick={onRefreshNodes}
          className="h-8 px-3 rounded-lg bg-[#1A1918] hover:bg-[#222120] disabled:opacity-40 border border-white/[0.08] text-xs font-medium text-[#F4F1EC] flex items-center gap-2 shrink-0"
        >
          <RefreshCw
            className={`w-3.5 h-3.5 ${isRefreshing ? 'animate-spin' : ''}`}
            strokeWidth={1.5}
          />
          <span>Düğümleri yenile</span>
        </button>
      </div>

      {/* Unified Metric Strip */}
      <div className="bg-[#1A1918] border border-white/[0.08] rounded-xl grid grid-cols-2 lg:grid-cols-4 divide-y lg:divide-y-0 lg:divide-x divide-white/[0.08]">
        <div className="p-4">
          <div className="text-xs text-[#A6A19B]">Kanal 1 · oyun / sistem sesi</div>
          <div className="text-lg font-medium font-mono tabular-nums text-[#F4F1EC] mt-1">
            {gameAudioEnabled ? 'Aktif' : 'Kapalı'} · {gameCount} düğüm
          </div>
          <div className="text-xs font-mono text-[#75706A] mt-0.5 truncate">
            %{gameVolumePct} · {daemonConfig?.audio.game_device || 'varsayılan çıkış'}
          </div>
        </div>
        <div className="p-4">
          <div className="text-xs text-[#A6A19B]">Kanal 2 · mikrofon</div>
          <div className="text-lg font-medium font-mono tabular-nums text-[#F4F1EC] mt-1">
            {micAudioEnabled ? 'Aktif' : 'Kapalı'} · {micCount} düğüm
          </div>
          <div className="text-xs font-mono text-[#75706A] mt-0.5 truncate">
            %{micVolumePct} · {daemonConfig?.audio.mic_device || 'varsayılan giriş'}
          </div>
        </div>
        <div className="p-4">
          <div className="text-xs text-[#A6A19B]">Sohbet uygulamaları</div>
          <div className="text-lg font-medium font-mono tabular-nums text-[#F4F1EC] mt-1">
            {chatCount} düğüm
          </div>
          <div className="text-xs font-mono text-[#75706A] mt-0.5">
            Ayrı sanal kanal: Aşama 5
          </div>
        </div>
        <div className="p-4">
          <div className="text-xs text-[#A6A19B]">Medya / tarayıcı</div>
          <div className="text-lg font-medium font-mono tabular-nums text-[#DE836C] mt-1">
            {excludedCount} düğüm
          </div>
          <div className="text-xs text-[#75706A] mt-0.5">
            Uygulama bazlı hariç tutma: Aşama 5
          </div>
        </div>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
        {/* Live PipeWire Nodes from pw-dump */}
        <section
          aria-label="Aktif PipeWire uygulama düğümleri"
          className="lg:col-span-8 bg-[#1A1918] border border-white/[0.08] rounded-xl overflow-hidden"
        >
          <div className="px-5 py-4 border-b border-white/[0.08] flex items-baseline justify-between gap-2">
            <h2 className="text-sm font-medium text-[#F4F1EC]">
              Canlı PipeWire düğümleri (pw-dump)
            </h2>
            <span className="text-xs font-mono text-[#75706A]">
              48 kHz · F32LE stereo
            </span>
          </div>

          {nodes.length === 0 ? (
            <div className="p-8 text-center text-xs text-[#75706A]">
              {daemonOnline
                ? 'Aktif PipeWire ses düğümü bulunamadı.'
                : 'Düğümleri görmek için blaze-motiond servisini başlatın.'}
            </div>
          ) : (
            <div className="divide-y divide-white/[0.06]">
              {nodes.map((node) => (
                <div
                  key={node.id}
                  className="px-5 py-4 flex flex-col sm:flex-row sm:items-center justify-between gap-4 hover:bg-[#201F1E] transition-colors duration-150"
                >
                  <div className="space-y-1 min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[13px] font-medium text-[#F4F1EC] truncate">
                        {node.appName}
                      </span>
                      <span className="text-xs font-mono tabular-nums text-[#75706A]">
                        #{node.id}
                      </span>
                    </div>
                    <div className="text-xs font-mono text-[#75706A] truncate">
                      {node.binary}
                    </div>
                  </div>

                  <div className="sm:w-64 shrink-0">
                    <label htmlFor={`bus-select-${node.id}`} className="sr-only">
                      {node.appName} kayıt kanalı
                    </label>
                    <select
                      id={`bus-select-${node.id}`}
                      value={node.assignedBus}
                      disabled
                      title="Uygulama bazlı sanal sink yönlendirme Aşama 5'te uygulanacaktır"
                      className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#75706A] opacity-65 cursor-not-allowed"
                    >
                      {BUS_OPTIONS.map((opt) => (
                        <option key={opt.id} value={opt.id}>
                          {opt.label} (Aşama 5)
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>

        {/* Real Audio Capture Switches + Honest Disabled Stage-5 DSP */}
        <section
          aria-label="Kayıt ses izleri ve mikrofon filtreleri"
          className="lg:col-span-4 bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 space-y-5"
        >
          <h2 className="text-sm font-medium text-[#F4F1EC]">
            Kayıt ses kanalları
          </h2>

          <div className="space-y-4">
            <div className="flex items-start justify-between gap-3">
              <div>
                <div className="text-xs font-medium text-[#F4F1EC]">
                  Oyun / masaüstü sesi kaydet
                </div>
                <p className="text-xs text-[#75706A] mt-0.5 leading-relaxed">
                  Varsayılan çıkış monitörünü Kanal 1 (AAC 160 kbps) olarak kaydeder
                </p>
              </div>
              <button
                type="button"
                role="switch"
                disabled={!daemonOnline}
                aria-label="Oyun ve masaüstü sesi kaydı"
                aria-checked={gameAudioEnabled}
                onClick={() => onToggleAudioTrack('game', !gameAudioEnabled)}
                className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 shrink-0 disabled:opacity-40 ${
                  gameAudioEnabled
                    ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                    : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                }`}
              >
                {gameAudioEnabled ? 'Açık' : 'Kapalı'}
              </button>
            </div>

            <div className="flex items-start justify-between gap-3 pt-4 border-t border-white/[0.08]">
              <div>
                <div className="text-xs font-medium text-[#F4F1EC]">
                  Mikrofon kaydı
                </div>
                <p className="text-xs text-[#75706A] mt-0.5 leading-relaxed">
                  Gizlilik için varsayılan kapalıdır; açıldığında sesiniz kliplere yansır
                </p>
              </div>
              <button
                type="button"
                role="switch"
                disabled={!daemonOnline}
                aria-label="Mikrofon kaydı"
                aria-checked={micAudioEnabled}
                onClick={() => onToggleAudioTrack('mic', !micAudioEnabled)}
                className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 shrink-0 disabled:opacity-40 ${
                  micAudioEnabled
                    ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                    : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                }`}
              >
                {micAudioEnabled ? 'Açık' : 'Kapalı'}
              </button>
            </div>

            <div className="flex items-start justify-between gap-3 pt-4 border-t border-white/[0.08]">
              <div>
                <div className="text-xs font-medium text-[#F4F1EC]">
                  Ayrı ses izleri (çoklu kanal)
                </div>
                <p className="text-xs text-[#75706A] mt-0.5 leading-relaxed">
                  Kapalıyken masaüstü + mikrofon tek AAC izinde birleştirilir; açıkken ayrı kanallar korunur
                </p>
              </div>
              <button
                type="button"
                role="switch"
                disabled={!daemonOnline}
                aria-label="Ayrı ses izleri"
                aria-checked={separateTracks}
                onClick={() =>
                  onUpdateAudioConfig(
                    { separate_tracks: !separateTracks },
                    !separateTracks
                      ? 'Ses modu: Ayrı ses izleri'
                      : 'Ses modu: Tek izde canlı miks'
                  )
                }
                className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 shrink-0 disabled:opacity-40 ${
                  separateTracks
                    ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                    : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                }`}
              >
                {separateTracks ? 'Çoklu iz' : 'Tek iz miks'}
              </button>
            </div>

            {/* Explicitly disabled Stage-5 features (no fake toggles) */}
            <div className="pt-4 border-t border-white/[0.08] space-y-4 opacity-60">
              <div className="flex items-start justify-between gap-3">
                <div>
                  <div className="text-xs font-medium text-[#F4F1EC]">
                    RNNoise gürültü bastırma
                  </div>
                  <p className="text-xs text-[#75706A] mt-0.5">
                    Uygulanmadı (Aşama 5)
                  </p>
                </div>
                <button
                  type="button"
                  disabled
                  title="Not implemented"
                  className="h-8 px-3 rounded-lg text-xs font-medium border bg-[#131312] border-white/[0.08] text-[#75706A] cursor-not-allowed shrink-0"
                >
                  Yakında
                </button>
              </div>

              <div className="space-y-2">
                <div className="flex justify-between text-xs">
                  <label htmlFor="noise-gate-slider" className="text-[#A6A19B]">
                    Gürültü eşiği (Uygulanmadı · Aşama 5)
                  </label>
                  <span className="font-mono tabular-nums text-[#75706A]">—</span>
                </div>
                <input
                  id="noise-gate-slider"
                  type="range"
                  disabled
                  title="Not implemented"
                  min={-60}
                  max={-15}
                  value={-42}
                  readOnly
                  className="w-full accent-[#75706A] cursor-not-allowed"
                />
              </div>

              <div className="flex items-start justify-between gap-3">
                <div>
                  <div className="text-xs font-medium text-[#F4F1EC]">
                    Yerel sesli tetikleme (&quot;klip al&quot;)
                  </div>
                  <p className="text-xs text-[#75706A] mt-0.5">
                    Uygulanmadı (Aşama 5)
                  </p>
                </div>
                <button
                  type="button"
                  disabled
                  title="Not implemented"
                  className="h-8 px-3 rounded-lg text-xs font-medium border bg-[#131312] border-white/[0.08] text-[#75706A] cursor-not-allowed shrink-0"
                >
                  Yakında
                </button>
              </div>
            </div>
          </div>
        </section>
      </div>
    </div>
  );
};
