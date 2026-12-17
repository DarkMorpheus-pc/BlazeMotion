import React, { useState } from 'react';
import { Trash2 } from 'lucide-react';
import { DaemonGameProfile } from '../api/daemonClient';
import { OsdCorner, RecorderSettings } from '../types/clip';

interface AutoCaptureViewProps {
  games: DaemonGameProfile[];
  daemonOnline: boolean;
  settings: RecorderSettings;
  onAddGameProfile: (profile: DaemonGameProfile) => Promise<{ ok: boolean; error?: string }>;
  onDeleteGameProfile: (name: string) => Promise<void>;
  onUpdateSettings: (patch: Partial<RecorderSettings>) => void;
}

const CORNER_LABELS: { id: OsdCorner; label: string }[] = [
  { id: 'top-right', label: 'Sağ üst' },
  { id: 'top-left', label: 'Sol üst' },
  { id: 'bottom-right', label: 'Sağ alt' },
  { id: 'bottom-left', label: 'Sol alt' },
];

export const AutoCaptureView: React.FC<AutoCaptureViewProps> = ({
  games,
  daemonOnline,
  settings,
  onAddGameProfile,
  onDeleteGameProfile,
  onUpdateSettings,
}) => {
  const [gameName, setGameName] = useState('');
  const [appIdsInput, setAppIdsInput] = useState('');
  const [steamIdInput, setSteamIdInput] = useState('');
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleanGame = gameName.trim();
    const appIds = appIdsInput
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    const parsedSteam = steamIdInput.trim() ? Number(steamIdInput.trim()) : null;

    if (!cleanGame) {
      setFormError('Oyun adı zorunludur');
      return;
    }
    if (appIds.length === 0 && (parsedSteam === null || !Number.isInteger(parsedSteam) || parsedSteam <= 0)) {
      setFormError('En az bir Niri app_id veya geçerli bir Steam AppID girin');
      return;
    }

    setSaving(true);
    setFormError(null);
    const res = await onAddGameProfile({
      name: cleanGame,
      app_ids: appIds,
      steam_app_id: parsedSteam && Number.isInteger(parsedSteam) && parsedSteam > 0 ? parsedSteam : null,
    });
    setSaving(false);

    if (!res.ok) {
      setFormError(res.error ?? 'Kural kaydedilemedi');
      return;
    }

    setGameName('');
    setAppIdsInput('');
    setSteamIdInput('');
  };

  return (
    <div className="p-6 max-w-[1440px] mx-auto space-y-6">
      <div className="pb-5 border-b border-white/[0.08]">
        <h1 className="text-xl font-medium tracking-tight text-[#F4F1EC] text-balance">
          Niri oyun algılama ve bildirim katmanı
        </h1>
        <p className="text-[13px] text-[#A6A19B] mt-1">
          Steam, Proton, Gamescope ve özel [[games]] kurallarını Niri EventStream üzerinden sıfır yoklamayla algılar
        </p>
      </div>

      <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
        <div className="lg:col-span-8 space-y-6">
          <section
            aria-label="Tanımlı özel oyun profilleri"
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl overflow-hidden"
          >
            <div className="px-5 py-4 border-b border-white/[0.08] flex items-baseline justify-between gap-2">
              <h2 className="text-sm font-medium text-[#F4F1EC]">
                Özel oyun kuralları ({games.length} kural · config.toml)
              </h2>
              <span className="text-xs text-[#75706A]">
                Steam oyunları kural olmadan da otomatik tanınır
              </span>
            </div>

            {games.length === 0 ? (
              <div className="p-6 text-xs text-[#75706A]">
                Henüz özel [[games]] kuralı eklenmedi. Steam/Proton ve Gamescope oyunları otomatik algılanır; harici veya Wine oyunları için aşağıdan kural ekleyebilirsiniz.
              </div>
            ) : (
              <div className="divide-y divide-white/[0.06]">
                {games.map((g) => (
                  <div
                    key={g.name}
                    className="px-5 py-4 flex items-center justify-between gap-4 hover:bg-[#201F1E] transition-colors duration-150"
                  >
                    <div className="space-y-1 min-w-0">
                      <div className="flex items-center flex-wrap gap-2">
                        <span className="text-[13px] font-medium text-[#F4F1EC]">
                          {g.name}
                        </span>
                        {g.steam_app_id && (
                          <span className="text-xs font-mono text-[#A6A19B]">
                            steam_app_{g.steam_app_id}
                          </span>
                        )}
                      </div>
                      {g.app_ids.length > 0 && (
                        <div className="text-xs font-mono text-[#DE836C]">
                          {g.app_ids.join(', ')}
                        </div>
                      )}
                    </div>

                    <button
                      type="button"
                      disabled={!daemonOnline}
                      onClick={() => onDeleteGameProfile(g.name)}
                      aria-label={`${g.name} kuralını kaldır`}
                      className="h-8 w-8 rounded-lg bg-[#131312] hover:bg-[#361D1A] disabled:opacity-40 border border-white/[0.08] text-[#A6A19B] hover:text-[#F4D9D6] flex items-center justify-center transition-colors duration-150 shrink-0"
                    >
                      <Trash2 className="w-4 h-4" strokeWidth={1.5} />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </section>

          {/* Add New Real [[games]] Rule to config.toml */}
          <form
            onSubmit={handleSubmit}
            className="bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 space-y-4"
          >
            <h3 className="text-sm font-medium text-[#F4F1EC]">
              Yeni Niri oyun kuralı ekle ([[games]])
            </h3>

            <div className="grid grid-cols-1 sm:grid-cols-3 gap-4">
              <div className="space-y-1">
                <label htmlFor="new-prof-game" className="block text-xs text-[#A6A19B]">
                  Oyun adı
                </label>
                <input
                  id="new-prof-game"
                  type="text"
                  placeholder="Helldivers 2"
                  value={gameName}
                  onChange={(e) => {
                    setGameName(e.target.value);
                    if (formError) setFormError(null);
                  }}
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs text-[#F4F1EC] placeholder:text-[#75706A] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
                />
              </div>

              <div className="space-y-1">
                <label htmlFor="new-prof-binary" className="block text-xs text-[#A6A19B]">
                  Niri app_id (virgülle ayırın)
                </label>
                <input
                  id="new-prof-binary"
                  type="text"
                  placeholder="helldivers2.exe"
                  value={appIdsInput}
                  onChange={(e) => {
                    setAppIdsInput(e.target.value);
                    if (formError) setFormError(null);
                  }}
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono text-[#F4F1EC] placeholder:text-[#75706A] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
                />
              </div>

              <div className="space-y-1">
                <label htmlFor="new-prof-steam" className="block text-xs text-[#A6A19B]">
                  Steam AppID (isteğe bağlı)
                </label>
                <input
                  id="new-prof-steam"
                  type="number"
                  min={1}
                  placeholder="553850"
                  value={steamIdInput}
                  onChange={(e) => {
                    setSteamIdInput(e.target.value);
                    if (formError) setFormError(null);
                  }}
                  className="w-full h-9 px-3 bg-[#131312] border border-white/[0.08] rounded-lg text-xs font-mono text-[#F4F1EC] placeholder:text-[#75706A] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
                />
              </div>
            </div>

            {formError && (
              <div role="alert" className="text-xs text-[#F4D9D6]">
                {formError}
              </div>
            )}

            <div className="flex items-center justify-between gap-4 pt-1">
              <span className="text-xs text-[#75706A]">
                CS2 GSI / MangoHud otomatik skor tetikleyicileri: Uygulanmadı (Aşama 5)
              </span>
              <button
                type="submit"
                disabled={!daemonOnline || saving}
                className="h-9 px-4 rounded-lg bg-[#C86850] hover:bg-[#D4745C] disabled:opacity-40 text-[#131312] text-xs font-medium transition-colors duration-150 shrink-0"
              >
                {saving ? 'Kaydediliyor...' : 'Kuralı config.toml dosyasına ekle'}
              </button>
            </div>
          </form>
        </div>

        {/* Real OSD Settings persisted to config.toml */}
        <section
          aria-label="Ekran üstü bildirim ayarları"
          className="lg:col-span-4 bg-[#1A1918] border border-white/[0.08] rounded-xl p-5 space-y-5"
        >
          <h2 className="text-sm font-medium text-[#F4F1EC]">
            Ekran üstü bildirim (OSD)
          </h2>

          <div className="space-y-4">
            <div className="flex items-center justify-between gap-3">
              <div>
                <div className="text-xs font-medium text-[#F4F1EC]">
                  Klip kaydedildi bildirimi
                </div>
                <div className="text-xs text-[#75706A] mt-0.5">
                  config.toml içinde saklanır
                </div>
              </div>
              <button
                type="button"
                role="switch"
                disabled={!daemonOnline}
                aria-label="Ekran üstü bildirim"
                aria-checked={settings.osdEnabled}
                onClick={() => onUpdateSettings({ osdEnabled: !settings.osdEnabled })}
                className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 disabled:opacity-40 ${
                  settings.osdEnabled
                    ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                    : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                }`}
              >
                {settings.osdEnabled ? 'Açık' : 'Kapalı'}
              </button>
            </div>

            <div className="flex items-center justify-between gap-3 pt-4 border-t border-white/[0.08]">
              <div>
                <div className="text-xs font-medium text-[#F4F1EC]">
                  Kayıt bildirim sesi
                </div>
                <div className="text-xs text-[#75706A] mt-0.5">
                  Klip yazıldığında sesli uyarı tercihi
                </div>
              </div>
              <button
                type="button"
                role="switch"
                disabled={!daemonOnline}
                aria-label="Kayıt bildirim sesi"
                aria-checked={settings.osdSoundCue}
                onClick={() => onUpdateSettings({ osdSoundCue: !settings.osdSoundCue })}
                className={`h-8 px-3 rounded-lg text-xs font-medium border transition-colors duration-150 disabled:opacity-40 ${
                  settings.osdSoundCue
                    ? 'surface-active border-[#C86850]/50 text-[#DE836C]'
                    : 'bg-[#131312] border-white/[0.08] text-[#75706A]'
                }`}
              >
                {settings.osdSoundCue ? 'Açık' : 'Kapalı'}
              </button>
            </div>

            <div className="space-y-2 pt-4 border-t border-white/[0.08]">
              <span className="block text-xs text-[#A6A19B]">Bildirim köşesi</span>
              <div className="grid grid-cols-2 gap-2">
                {CORNER_LABELS.map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    disabled={!daemonOnline}
                    onClick={() => onUpdateSettings({ osdCorner: c.id })}
                    aria-pressed={settings.osdCorner === c.id}
                    className={`h-8 px-3 rounded-lg border text-xs transition-colors duration-150 disabled:opacity-40 ${
                      settings.osdCorner === c.id
                        ? 'surface-active border-[#C86850]/60 text-[#F4F1EC] font-medium'
                        : 'bg-[#131312] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC]'
                    }`}
                  >
                    {c.label}
                  </button>
                ))}
              </div>
            </div>
          </div>
        </section>
      </div>
    </div>
  );
};
