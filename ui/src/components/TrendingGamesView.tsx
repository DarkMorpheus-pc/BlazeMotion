import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  Gamepad2,
  PauseCircle,
  Play,
  RefreshCw,
  Square,
  WifiOff,
} from 'lucide-react';
import {
  AutoCaptureProfile,
  DetectedPlayedGame,
  PostGameSyncState,
  SteamGameItem,
  SteamRecommendationResponse,
  SteamTrendingResponse,
} from '../types/clip';
import { RECOMMENDATION_CATEGORIES } from '../utils/recommendationLogic';
import {
  buildSuggestedProcessBinary,
  deriveFallbackAmbientPair,
  extractDominantAmbientPairFromRgba,
  isAllowedSteamUrl,
} from '../utils/steamLogic';

interface TrendingGamesViewProps {
  activeWatchedGame: string;
  watchedProfileGames: string[];
  detectedGames: DetectedPlayedGame[];
  postGameSync: PostGameSyncState;
  syncGeneration: number;
  onSelectDetectedGame: (gameName: string) => void;
  onEnterGameSession: () => void;
  onExitGameSession: () => void;
  onWatchSteamGame: (
    game: SteamGameItem,
    suggestedProfile: Omit<AutoCaptureProfile, 'id'>
  ) => void;
}

type FeedMode = 'personalized' | 'global';
type DiscoveryFilter = 'all' | 'linux' | 'discounted';

export const TrendingGamesView: React.FC<TrendingGamesViewProps> = ({
  activeWatchedGame,
  watchedProfileGames,
  detectedGames,
  postGameSync,
  syncGeneration,
  onSelectDetectedGame,
  onEnterGameSession,
  onExitGameSession,
  onWatchSteamGame,
}) => {
  const [feedMode, setFeedMode] = useState<FeedMode>('personalized');
  const [isOffline, setIsOffline] = useState<boolean>(
    typeof navigator !== 'undefined' ? !navigator.onLine : false
  );
  const [loading, setLoading] = useState<boolean>(true);
  const [refreshing, setRefreshing] = useState<boolean>(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const [featuredGames, setFeaturedGames] = useState<SteamGameItem[]>([]);
  const [discoverGames, setDiscoverGames] = useState<SteamGameItem[]>([]);
  const [fetchedAtIso, setFetchedAtIso] = useState<string>('');

  const [selectedAppId, setSelectedAppId] = useState<number | null>(null);
  const [activeShotIndex, setActiveShotIndex] = useState<number>(0);
  const [rankPage, setRankPage] = useState<number>(0);
  const [discoverFilter, setDiscoverFilter] = useState<DiscoveryFilter>('all');
  const [discoverPage, setDiscoverPage] = useState<number>(0);
  const [failedImages, setFailedImages] = useState<Record<string, boolean>>({});

  const ambientCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const hasLoadedInitialRef = useRef<boolean>(false);

  const markImageFailed = useCallback((url: string) => {
    setFailedImages((prev) => (prev[url] ? prev : { ...prev, [url]: true }));
  }, []);

  const activeCategoryMeta =
    RECOMMENDATION_CATEGORIES[postGameSync.lastSyncedCategory] ??
    RECOMMENDATION_CATEGORIES['open-world'];

  const fetchFeed = useCallback(
    async (
      mode: FeedMode,
      category: PostGameSyncState['lastSyncedCategory'],
      basedOnGame: string,
      forceRefresh = false
    ) => {
      if (typeof navigator !== 'undefined' && !navigator.onLine) {
        setIsOffline(true);
        setLoading(false);
        setRefreshing(false);
        return;
      }

      if (forceRefresh || hasLoadedInitialRef.current) {
        setRefreshing(true);
      } else {
        setLoading(true);
      }
      setErrorMessage(null);

      try {
        const endpoint =
          mode === 'personalized'
            ? `/api/steam/recommendations?category=${encodeURIComponent(
                category
              )}&basedOn=${encodeURIComponent(basedOnGame)}${
                forceRefresh ? '&refresh=1' : ''
              }`
            : forceRefresh
            ? '/api/steam/trending?refresh=1'
            : '/api/steam/trending';

        const res = await fetch(endpoint, {
          headers: { Accept: 'application/json' },
        });

        if (!res.ok) {
          const errBody = (await res.json().catch(() => null)) as {
            offline?: boolean;
            error?: string;
          } | null;
          if (res.status === 503 || errBody?.offline) {
            setIsOffline(true);
          } else {
            setErrorMessage(
              errBody?.error ?? 'Steam mağaza verileri şu an alınamadı'
            );
          }
          setLoading(false);
          setRefreshing(false);
          return;
        }

        const payload = (await res.json()) as
          | SteamRecommendationResponse
          | SteamTrendingResponse;

        hasLoadedInitialRef.current = true;
        setIsOffline(false);
        setFeaturedGames(payload.featured ?? []);
        setDiscoverGames(payload.discover ?? []);
        setFetchedAtIso(payload.fetchedAtIso ?? '');
        setRankPage(0);
        setDiscoverPage(0);
        setActiveShotIndex(0);

        if ((payload.featured ?? []).length > 0) {
          setSelectedAppId(payload.featured[0].appId);
        }
      } catch {
        setIsOffline(true);
      } finally {
        setLoading(false);
        setRefreshing(false);
      }
    },
    []
  );

  // Trigger network fetch ONLY when idle (!postGameSync.isInGame) — never mid-game, even on initial mount
  useEffect(() => {
    if (postGameSync.isInGame) {
      // Strictly block background network fetches while a game is running to guarantee zero FPS impact
      return;
    }
    fetchFeed(
      feedMode,
      postGameSync.lastSyncedCategory,
      postGameSync.lastSyncedGame,
      false
    );
  }, [
    feedMode,
    fetchFeed,
    postGameSync.isInGame,
    postGameSync.lastSyncedCategory,
    postGameSync.lastSyncedGame,
    syncGeneration,
  ]);

  useEffect(() => {
    const handleOnline = () => {
      setIsOffline(false);
      if (!postGameSync.isInGame) {
        fetchFeed(
          feedMode,
          postGameSync.lastSyncedCategory,
          postGameSync.lastSyncedGame,
          false
        );
      }
    };
    const handleOffline = () => {
      setIsOffline(true);
    };
    window.addEventListener('online', handleOnline);
    window.addEventListener('offline', handleOffline);
    return () => {
      window.removeEventListener('online', handleOnline);
      window.removeEventListener('offline', handleOffline);
    };
  }, [
    feedMode,
    fetchFeed,
    postGameSync.isInGame,
    postGameSync.lastSyncedCategory,
    postGameSync.lastSyncedGame,
  ]);

  const allGames = useMemo(
    () => [...featuredGames, ...discoverGames],
    [featuredGames, discoverGames]
  );

  const selectedGame = useMemo(() => {
    if (allGames.length === 0) return null;
    return (
      allGames.find((g) => g.appId === selectedAppId) ??
      featuredGames[0] ??
      allGames[0]
    );
  }, [allGames, featuredGames, selectedAppId]);

  const selectedRankIndex = useMemo(() => {
    if (!selectedGame) return 0;
    const idx = featuredGames.findIndex((g) => g.appId === selectedGame.appId);
    return idx >= 0 ? idx : -1;
  }, [featuredGames, selectedGame]);

  // Lazy-enrich screenshots/description when user selects a secondary discovery game (paused during in-game mode)
  useEffect(() => {
    if (!selectedGame || postGameSync.isInGame) return;
    if (selectedGame.shortDescription && selectedGame.screenshots.length > 2) {
      return;
    }
    let cancelled = false;
    (async () => {
      try {
        const res = await fetch(`/api/steam/game/${selectedGame.appId}`);
        if (!res.ok || cancelled) return;
        const details = (await res.json()) as {
          appId: number;
          screenshots?: string[];
          shortDescription?: string;
          genres?: string[];
          linuxNative?: boolean;
        };
        if (cancelled) return;

        const patchItem = (item: SteamGameItem): SteamGameItem => {
          if (item.appId !== details.appId) return item;
          return {
            ...item,
            screenshots:
              details.screenshots && details.screenshots.length > 0
                ? details.screenshots
                : item.screenshots,
            shortDescription: details.shortDescription || item.shortDescription,
            genres:
              details.genres && details.genres.length > 0
                ? details.genres
                : item.genres,
            linuxNative: details.linuxNative ? true : item.linuxNative,
          };
        };

        setFeaturedGames((prev) => prev.map(patchItem));
        setDiscoverGames((prev) => prev.map(patchItem));
      } catch {
        // Ignore background enrichment failure
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [postGameSync.isInGame, selectedGame]);

  const activeScreenshots = useMemo(() => {
    if (!selectedGame) return [];
    const valid = selectedGame.screenshots.filter(
      (u) => isAllowedSteamUrl(u) && !failedImages[u]
    );
    if (valid.length > 0) return valid;
    if (
      isAllowedSteamUrl(selectedGame.capsuleImage) &&
      !failedImages[selectedGame.capsuleImage]
    ) {
      return [selectedGame.capsuleImage];
    }
    return [];
  }, [failedImages, selectedGame]);

  const safeShotIndex =
    activeScreenshots.length > 0
      ? Math.min(activeShotIndex, activeScreenshots.length - 1)
      : 0;
  const activeStageImageUrl = activeScreenshots[safeShotIndex] ?? '';

  // Paint directional exterior ambient color bleed onto offscreen/backdrop canvas
  useEffect(() => {
    const canvas = ambientCanvasRef.current;
    if (!canvas || !selectedGame) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const paintGradientFallback = (
      primary: { r: number; g: number; b: number },
      secondary: { r: number; g: number; b: number }
    ) => {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      const grad = ctx.createLinearGradient(0, 0, canvas.width, canvas.height);
      grad.addColorStop(
        0,
        `rgba(${primary.r}, ${primary.g}, ${primary.b}, 0.92)`
      );
      grad.addColorStop(
        0.55,
        `rgba(${Math.round((primary.r + secondary.r) / 2)}, ${Math.round(
          (primary.g + secondary.g) / 2
        )}, ${Math.round((primary.b + secondary.b) / 2)}, 0.72)`
      );
      grad.addColorStop(
        1,
        `rgba(${secondary.r}, ${secondary.g}, ${secondary.b}, 0.88)`
      );
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, canvas.width, canvas.height);
    };

    const fallback = deriveFallbackAmbientPair(
      selectedGame.appId,
      selectedGame.name
    );
    paintGradientFallback(fallback.primary, fallback.secondary);

    const sourceUrl = activeStageImageUrl || selectedGame.capsuleImage;
    if (!isAllowedSteamUrl(sourceUrl)) return;

    let cancelled = false;
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.referrerPolicy = 'no-referrer';
    img.onload = () => {
      if (cancelled) return;
      try {
        const probe = document.createElement('canvas');
        probe.width = 24;
        probe.height = 24;
        const pCtx = probe.getContext('2d');
        if (pCtx) {
          pCtx.drawImage(img, 0, 0, 24, 24);
          const pixels = pCtx.getImageData(0, 0, 24, 24).data;
          const pair = extractDominantAmbientPairFromRgba(
            pixels,
            selectedGame.appId,
            selectedGame.name
          );
          paintGradientFallback(pair.primary, pair.secondary);
          ctx.globalAlpha = 0.55;
          ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
          ctx.globalAlpha = 1;
        }
      } catch {
        // Keep harmonized fallback gradient
      }
    };
    img.src = sourceUrl;

    return () => {
      cancelled = true;
    };
  }, [activeStageImageUrl, selectedGame]);

  const rankedPageSize = 4;
  const totalRankPages = Math.max(
    1,
    Math.ceil(featuredGames.length / rankedPageSize)
  );
  const safeRankPage = Math.min(rankPage, totalRankPages - 1);
  const visibleRankedGames = featuredGames.slice(
    safeRankPage * rankedPageSize,
    safeRankPage * rankedPageSize + rankedPageSize
  );

  const filteredDiscover = useMemo(() => {
    return discoverGames.filter((g) => {
      if (discoverFilter === 'linux') return g.linuxNative;
      if (discoverFilter === 'discounted') return g.discountPercent > 0;
      return true;
    });
  }, [discoverFilter, discoverGames]);

  const discoverPageSize = 4;
  const totalDiscoverPages = Math.max(
    1,
    Math.ceil(filteredDiscover.length / discoverPageSize)
  );
  const safeDiscoverPage = Math.min(discoverPage, totalDiscoverPages - 1);
  const visibleDiscoverGames = filteredDiscover.slice(
    safeDiscoverPage * discoverPageSize,
    safeDiscoverPage * discoverPageSize + discoverPageSize
  );

  const handleSelectGame = (game: SteamGameItem) => {
    setSelectedAppId(game.appId);
    setActiveShotIndex(0);
  };

  const handleAssignWatchedGame = (game: SteamGameItem) => {
    const binaryName = buildSuggestedProcessBinary(game.name, game.linuxNative);
    onWatchSteamGame(game, {
      game: game.name,
      binaryName,
      runtime: game.linuxNative ? 'Native Vulkan' : 'Proton-GE 9',
      hookMethod: 'PipeWire Pencere Kancası',
      enabled: true,
      triggers: ['F8 döngüsel tampon', 'Otomatik pencere odak algılama'],
      leadSec: 25,
      trailSec: 5,
    });
  };

  const formattedFetchTime = useMemo(() => {
    if (!fetchedAtIso) return '';
    const d = new Date(fetchedAtIso);
    if (Number.isNaN(d.getTime())) return '';
    return `${String(d.getHours()).padStart(2, '0')}:${String(
      d.getMinutes()
    ).padStart(2, '0')}`;
  }, [fetchedAtIso]);

  return (
    <div className="p-6 max-w-[1440px] mx-auto space-y-6">
      {/* Page Header & Feed Mode Switch */}
      <div className="flex flex-col lg:flex-row lg:items-end justify-between gap-4 pb-5 border-b border-white/[0.08]">
        <div>
          <h1 className="text-xl font-medium tracking-tight text-[#F4F1EC] text-balance">
            Trend ve yeni oyunlar
          </h1>
          <p className="text-[13px] text-[#A6A19B] mt-1">
            {feedMode === 'personalized'
              ? `${postGameSync.lastSyncedGame} kayıtlarınızdan algılanan "${activeCategoryMeta.label}" kategorisine uygun oyunlar`
              : 'Steam mağazasındaki genel yeni çıkışlar ve popüler oyunlar'}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2.5 shrink-0">
          <div
            role="group"
            aria-label="Öneri akışı modu"
            className="flex items-center gap-1 p-1 bg-[#1A1918] border border-white/[0.08] rounded-lg"
          >
            <button
              type="button"
              onClick={() => setFeedMode('personalized')}
              aria-pressed={feedMode === 'personalized'}
              className={`h-7 px-3 rounded-[6px] text-xs transition-colors duration-150 whitespace-nowrap shrink-0 ${
                feedMode === 'personalized'
                  ? 'surface-active font-medium text-[#F4F1EC]'
                  : 'text-[#A6A19B] hover:text-[#F4F1EC]'
              }`}
            >
              Oynadıklarınıza göre
            </button>
            <button
              type="button"
              onClick={() => setFeedMode('global')}
              aria-pressed={feedMode === 'global'}
              className={`h-7 px-3 rounded-[6px] text-xs transition-colors duration-150 whitespace-nowrap shrink-0 ${
                feedMode === 'global'
                  ? 'surface-active font-medium text-[#F4F1EC]'
                  : 'text-[#A6A19B] hover:text-[#F4F1EC]'
              }`}
            >
              Genel Steam trendleri
            </button>
          </div>

          <button
            type="button"
            onClick={() =>
              fetchFeed(
                feedMode,
                postGameSync.lastSyncedCategory,
                postGameSync.lastSyncedGame,
                true
              )
            }
            disabled={loading || refreshing || postGameSync.isInGame}
            title={
              postGameSync.isInGame
                ? 'Oyun açıkken FPS kaybını önlemek için ağ yenilemesi kilitlidir'
                : 'Steam verisini şimdi yenile'
            }
            className="h-9 px-3 rounded-lg bg-[#1A1918] hover:bg-[#222120] disabled:opacity-45 border border-white/[0.08] text-xs font-medium text-[#F4F1EC] transition-colors duration-150 flex items-center gap-2 whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
          >
            <RefreshCw
              className={`w-3.5 h-3.5 text-[#A6A19B] ${
                refreshing ? 'animate-spin' : ''
              }`}
              strokeWidth={1.5}
            />
            <span>Listeyi yenile</span>
          </button>
        </div>
      </div>

      {/* Zero-FPS-Drop Post-Game Auto-Sync & Automatic Clip Game Detection Panel */}
      <section
        aria-label="Otomatik oyun algılama ve oyun sonrası güncelleme durumu"
        className="bg-[#1A1918] border border-white/[0.08] rounded-xl p-4 space-y-3"
      >
        <div className="flex flex-col lg:flex-row lg:items-center justify-between gap-3">
          <div className="space-y-0.5 min-w-0">
            {postGameSync.isInGame ? (
              <div className="flex items-center gap-2 text-xs font-medium text-[#C99E67]">
                <PauseCircle className="w-4 h-4 shrink-0" strokeWidth={1.5} />
                <span>
                  Oyun çalışıyor ({postGameSync.activeGame}) · FPS düşüşünü önlemek için arka plan öneri güncellemesi oyun çıkışına ertelendi
                </span>
              </div>
            ) : (
              <div className="flex items-center flex-wrap gap-1.5 text-xs text-[#F4F1EC]">
                <span className="font-medium">Oyun sonrası otomatik eşitleme</span>
                <span aria-hidden="true" className="text-[#75706A]">
                  ·
                </span>
                <span className="text-[#DE836C]">{postGameSync.lastSyncedGame}</span>
                <span aria-hidden="true" className="text-[#75706A]">
                  ·
                </span>
                <span className="text-[#A6A19B]">{activeCategoryMeta.label}</span>
                {formattedFetchTime && !isOffline && (
                  <>
                    <span aria-hidden="true" className="text-[#75706A]">
                      ·
                    </span>
                    <span className="font-mono tabular-nums text-[#75706A]">
                      {postGameSync.lastSyncedAtLabel} ({formattedFetchTime})
                    </span>
                  </>
                )}
              </div>
            )}
            <p className="text-xs text-[#75706A]">
              {postGameSync.isInGame
                ? `Sırada bekleyen analiz: ${
                    postGameSync.pendingSyncGame ?? postGameSync.activeGame
                  } kapandığı anda kategori önerileri otomatik çekilecek`
                : 'Blaze Motion oyun sırasında ağ isteği göndermez; yalnızca oyun süreci kapandığında kayıtlarınızdaki kategoriye göre kendini günceller'}
            </p>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <span
              className={`h-8 px-3 rounded-lg border text-xs font-mono inline-flex items-center gap-2 whitespace-nowrap shrink-0 ${
                postGameSync.isInGame
                  ? 'bg-[#2B2316] border-[#C99E67]/40 text-[#EBD2AD]'
                  : 'bg-[#131312] border-white/[0.08] text-[#A6A19B]'
              }`}
            >
              {postGameSync.isInGame
                ? 'Oyun açık · Ağ kilitli'
                : 'Niri otomatik algılama aktif'}
            </span>
          </div>
        </div>

        {/* Detected Games from Local Recordings */}
        {detectedGames.length > 0 && (
          <div className="pt-3 border-t border-white/[0.06] flex flex-col sm:flex-row sm:items-center gap-2.5">
            <span className="text-xs text-[#75706A] whitespace-nowrap shrink-0">
              Kayıtlardan algılananlar:
            </span>
            <div
              role="group"
              aria-label="Kayıtlardan algılanan oyunlara göre öneri seç"
              className="flex items-center gap-2 overflow-x-auto pb-1 sm:pb-0"
            >
              {detectedGames.map((det) => {
                const isTarget =
                  feedMode === 'personalized' &&
                  (postGameSync.isInGame
                    ? (postGameSync.pendingSyncGame ?? postGameSync.activeGame) ===
                      det.game
                    : postGameSync.lastSyncedGame === det.game);

                return (
                  <button
                    key={det.game}
                    type="button"
                    onClick={() => {
                      setFeedMode('personalized');
                      onSelectDetectedGame(det.game);
                    }}
                    aria-pressed={isTarget}
                    className={`h-7 px-2.5 rounded-lg border text-xs transition-colors duration-150 whitespace-nowrap shrink-0 flex items-center gap-1.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850] ${
                      isTarget
                        ? 'surface-active border-[#C86850]/50 font-medium text-[#F4F1EC]'
                        : 'bg-[#131312] border-white/[0.08] text-[#A6A19B] hover:text-[#F4F1EC] hover:border-white/[0.14]'
                    }`}
                  >
                    <span>{det.game}</span>
                    <span aria-hidden="true" className="text-[#75706A]">
                      ·
                    </span>
                    <span className="text-[#DE836C]">{det.categoryLabel}</span>
                    {det.clipCount > 0 && (
                      <span className="font-mono tabular-nums text-[11px] text-[#75706A]">
                        ({det.clipCount})
                      </span>
                    )}
                  </button>
                );
              })}
            </div>
          </div>
        )}
      </section>

      {/* Offline State ("İnternete bağlı değilsiniz") */}
      {isOffline && (
        <section
          role="alert"
          aria-live="assertive"
          className="py-16 px-6 bg-[#1A1918] border border-white/[0.10] rounded-2xl text-center max-w-lg mx-auto space-y-4"
        >
          <div className="w-10 h-10 rounded-xl bg-[#222120] border border-white/[0.08] mx-auto flex items-center justify-center text-[#DE836C]">
            <WifiOff className="w-4 h-4" strokeWidth={1.5} />
          </div>
          <div className="space-y-1.5">
            <h2 className="text-base font-medium text-[#F4F1EC]">
              İnternete bağlı değilsiniz
            </h2>
            <p className="text-xs text-[#A6A19B] leading-relaxed">
              Kategori önerilerini ve trend oyunları Steam mağazasından çekmek için aktif internet bağlantısı gerekir. Yerel kayıt, F8 döngüsel tampon ve düzenleme stüdyosu çevrimdışı çalışmaya devam eder
            </p>
          </div>
          <div className="pt-1">
            <button
              type="button"
              disabled={postGameSync.isInGame}
              onClick={() =>
                fetchFeed(
                  feedMode,
                  postGameSync.lastSyncedCategory,
                  postGameSync.lastSyncedGame,
                  true
                )
              }
              className="h-9 px-4 rounded-lg bg-[#C86850] hover:bg-[#D4745C] disabled:opacity-40 text-[#131312] text-xs font-medium transition-colors duration-150 inline-flex items-center gap-2 whitespace-nowrap"
            >
              <RefreshCw className="w-3.5 h-3.5" strokeWidth={1.5} />
              <span>Bağlantıyı tekrar dene</span>
            </button>
          </div>
        </section>
      )}

      {/* Non-offline Error State */}
      {!isOffline && errorMessage && !loading && (
        <section
          role="alert"
          className="py-12 px-6 bg-[#1A1918] border border-white/[0.10] rounded-2xl text-center max-w-lg mx-auto space-y-4"
        >
          <h2 className="text-sm font-medium text-[#F4F1EC]">{errorMessage}</h2>
          <button
            type="button"
            disabled={postGameSync.isInGame}
            onClick={() =>
              fetchFeed(
                feedMode,
                postGameSync.lastSyncedCategory,
                postGameSync.lastSyncedGame,
                true
              )
            }
            className="h-9 px-4 rounded-lg bg-[#C86850] hover:bg-[#D4745C] disabled:opacity-40 text-[#131312] text-xs font-medium transition-colors duration-150"
          >
            Tekrar dene
          </button>
        </section>
      )}

      {/* Loading Skeleton matching Showcase geometry */}
      {!isOffline && loading && (
        <div
          aria-busy="true"
          aria-label="Steam oyun önerileri yükleniyor"
          className="bg-[#1A1918] border border-white/[0.08] rounded-2xl p-6 grid grid-cols-1 xl:grid-cols-12 gap-6"
        >
          <div className="xl:col-span-7 space-y-4">
            <div className="aspect-video w-full rounded-xl bg-[#222120] animate-pulse" />
            <div className="h-5 w-56 rounded bg-[#222120] animate-pulse" />
            <div className="h-4 w-full max-w-md rounded bg-[#222120] animate-pulse" />
          </div>
          <div className="xl:col-span-5 grid grid-cols-2 gap-3">
            {[0, 1, 2, 3].map((idx) => (
              <div
                key={idx}
                className="aspect-video rounded-xl bg-[#222120] animate-pulse"
              />
            ))}
          </div>
        </div>
      )}

      {/* Medal-Inspired Featured Showcase with Exterior Ambient Color Bleed */}
      {!isOffline && !loading && !errorMessage && selectedGame && (
        <>
          <section
            aria-label="Öne çıkan oyun vitrini"
            className="relative isolate pt-2 pb-2"
          >
            {/* Exterior Ambient Bleed Layer */}
            <div
              aria-hidden="true"
              className="absolute -inset-4 sm:-inset-6 -z-10 pointer-events-none select-none opacity-55 blur-3xl transition-opacity duration-200"
            >
              <canvas
                ref={ambientCanvasRef}
                width={96}
                height={54}
                className="w-full h-full rounded-3xl"
              />
            </div>

            {/* Single-Elevation Dark Showcase Frame */}
            <div className="bg-[#181716]/95 border border-white/[0.11] rounded-2xl p-5 sm:p-6 grid grid-cols-1 xl:grid-cols-12 gap-6 items-start">
              {/* Left Column: 16:9 Gameplay Screenshot Stage + Selected Game Details */}
              <div className="xl:col-span-7 space-y-4">
                <div className="relative aspect-video rounded-xl overflow-hidden bg-[#131312]">
                  {activeStageImageUrl ? (
                    <img
                      src={activeStageImageUrl}
                      alt={`${selectedGame.name} oyun içi ekran görüntüsü`}
                      referrerPolicy="no-referrer"
                      onError={() => markImageFailed(activeStageImageUrl)}
                      className="w-full h-full object-cover"
                    />
                  ) : (
                    <div className="w-full h-full flex flex-col items-center justify-center text-[#A6A19B] p-6">
                      <Gamepad2 className="w-6 h-6 mb-2" strokeWidth={1.5} />
                      <span className="text-sm font-medium text-[#F4F1EC]">
                        {selectedGame.name}
                      </span>
                    </div>
                  )}

                  {/* Measured Contrast Scrim + Screenshot Navigation */}
                  <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/80 via-black/30 to-transparent p-3 flex items-center justify-between gap-3">
                    <div className="text-xs text-[#F4F1EC] font-mono tabular-nums">
                      {feedMode === 'personalized'
                        ? selectedRankIndex >= 0
                          ? `#${selectedRankIndex + 1} ${activeCategoryMeta.shortTag.toLowerCase()} eşleşmesi`
                          : `${activeCategoryMeta.shortTag} keşfi`
                        : selectedRankIndex >= 0
                        ? `#${selectedRankIndex + 1} trend sıralaması`
                        : 'Yeni keşif'}
                      {activeScreenshots.length > 1
                        ? ` · Kare ${safeShotIndex + 1}/${activeScreenshots.length}`
                        : ''}
                    </div>

                    {activeScreenshots.length > 1 && (
                      <div className="flex items-center gap-1.5">
                        <button
                          type="button"
                          onClick={() =>
                            setActiveShotIndex((prev) =>
                              prev <= 0 ? activeScreenshots.length - 1 : prev - 1
                            )
                          }
                          aria-label="Önceki ekran görüntüsü"
                          className="h-7 w-7 rounded-lg bg-black/55 hover:bg-black/75 border border-white/[0.14] text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
                        >
                          <ChevronLeft className="w-4 h-4" strokeWidth={1.5} />
                        </button>
                        <button
                          type="button"
                          onClick={() =>
                            setActiveShotIndex((prev) =>
                              prev >= activeScreenshots.length - 1 ? 0 : prev + 1
                            )
                          }
                          aria-label="Sonraki ekran görüntüsü"
                          className="h-7 w-7 rounded-lg bg-black/55 hover:bg-black/75 border border-white/[0.14] text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
                        >
                          <ChevronRight className="w-4 h-4" strokeWidth={1.5} />
                        </button>
                      </div>
                    )}
                  </div>
                </div>

                {/* Thumbnail Strip */}
                {activeScreenshots.length > 1 && (
                  <div
                    role="group"
                    aria-label="Ekran görüntüsü kareleri"
                    className="grid grid-cols-5 gap-2"
                  >
                    {activeScreenshots.slice(0, 5).map((shotUrl, idx) => {
                      const isCurrent = idx === safeShotIndex;
                      return (
                        <button
                          key={shotUrl}
                          type="button"
                          onClick={() => setActiveShotIndex(idx)}
                          aria-label={`${idx + 1}. ekran görüntüsünü göster`}
                          aria-pressed={isCurrent}
                          className={`aspect-video rounded-lg overflow-hidden bg-[#131312] transition-opacity duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850] ${
                            isCurrent
                              ? 'ring-2 ring-[#C86850] opacity-100'
                              : 'opacity-60 hover:opacity-90'
                          }`}
                        >
                          <img
                            src={shotUrl}
                            alt=""
                            referrerPolicy="no-referrer"
                            onError={() => markImageFailed(shotUrl)}
                            className="w-full h-full object-cover"
                          />
                        </button>
                      );
                    })}
                  </div>
                )}

                {/* Game Metadata & Workflow Actions below Preview */}
                <div className="pt-1 flex flex-col sm:flex-row sm:items-start justify-between gap-4">
                  <div className="space-y-1.5 min-w-0">
                    <div className="flex items-center flex-wrap gap-1.5 text-xs text-[#A6A19B]">
                      {feedMode === 'personalized' && (
                        <>
                          <span className="text-[#DE836C]">
                            {postGameSync.lastSyncedGame} benzeri
                          </span>
                          <span aria-hidden="true">·</span>
                        </>
                      )}
                      <span
                        className={
                          feedMode === 'personalized'
                            ? 'text-[#A6A19B]'
                            : 'text-[#DE836C]'
                        }
                      >
                        {selectedGame.linuxNative
                          ? 'Linux yerel destekli'
                          : 'Proton / Wine uyumlu'}
                      </span>
                      {selectedGame.genres.map((genre) => (
                        <React.Fragment key={genre}>
                          <span aria-hidden="true">·</span>
                          <span>{genre}</span>
                        </React.Fragment>
                      ))}
                      <span aria-hidden="true">·</span>
                      <span className="font-mono tabular-nums text-[#F4F1EC]">
                        {selectedGame.priceLabel}
                      </span>
                      {selectedGame.discountPercent > 0 && (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="font-mono tabular-nums text-[#7D9B80]">
                            -%{selectedGame.discountPercent}
                          </span>
                        </>
                      )}
                    </div>

                    <h2 className="text-lg font-medium text-[#F4F1EC] tracking-tight">
                      {selectedGame.name}
                    </h2>

                    {selectedGame.shortDescription && (
                      <p className="text-[13px] text-[#A6A19B] leading-relaxed line-clamp-2 max-w-2xl">
                        {selectedGame.shortDescription}
                      </p>
                    )}
                  </div>

                  <div className="flex items-center gap-2 shrink-0 pt-0.5">
                    {activeWatchedGame === selectedGame.name ? (
                      <span className="h-9 px-3.5 rounded-lg surface-active border border-[#C86850]/40 text-xs font-medium text-[#DE836C] inline-flex items-center gap-2 whitespace-nowrap shrink-0">
                        <Check className="w-4 h-4" strokeWidth={1.5} />
                        <span>Şu an izleniyor</span>
                      </span>
                    ) : (
                      <button
                        type="button"
                        onClick={() => handleAssignWatchedGame(selectedGame)}
                        className="h-9 px-3.5 rounded-lg bg-[#C86850] hover:bg-[#D4745C] text-[#131312] text-xs font-medium transition-colors duration-150 inline-flex items-center gap-2 whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#DE836C]"
                      >
                        <span>
                          {watchedProfileGames.includes(selectedGame.name)
                            ? 'Aktif sürece al'
                            : 'İzlenen oyuna ata'}
                        </span>
                      </button>
                    )}

                    <a
                      href={
                        isAllowedSteamUrl(selectedGame.storeUrl)
                          ? selectedGame.storeUrl
                          : 'https://store.steampowered.com/'
                      }
                      target="_blank"
                      rel="noopener noreferrer"
                      className="h-9 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.10] text-xs font-medium text-[#F4F1EC] transition-colors duration-150 inline-flex items-center gap-1.5 whitespace-nowrap shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850]"
                    >
                      <span>Steam</span>
                      <ExternalLink
                        className="w-3.5 h-3.5 text-[#A6A19B]"
                        strokeWidth={1.5}
                      />
                    </a>
                  </div>
                </div>
              </div>

              {/* Right Column: Ranked Poster Cards (#1, #2, #3, #4 with < > controls) */}
              <div className="xl:col-span-5 space-y-3">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-medium text-[#A6A19B] truncate">
                    {feedMode === 'personalized'
                      ? `${activeCategoryMeta.shortTag} öneri sıralaması`
                      : 'Öne çıkan sıralama'}
                  </span>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <span className="text-xs font-mono tabular-nums text-[#75706A] mr-1">
                      {safeRankPage + 1} / {totalRankPages}
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        setRankPage((p) => (p <= 0 ? totalRankPages - 1 : p - 1))
                      }
                      disabled={totalRankPages <= 1}
                      aria-label="Önceki sıralama sayfası"
                      className="h-7 w-7 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
                    >
                      <ChevronLeft className="w-4 h-4" strokeWidth={1.5} />
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setRankPage((p) => (p >= totalRankPages - 1 ? 0 : p + 1))
                      }
                      disabled={totalRankPages <= 1}
                      aria-label="Sonraki sıralama sayfası"
                      className="h-7 w-7 rounded-lg bg-[#222120] hover:bg-[#292826] disabled:opacity-40 text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
                    >
                      <ChevronRight className="w-4 h-4" strokeWidth={1.5} />
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  {visibleRankedGames.map((game, idx) => {
                    const absoluteRank = safeRankPage * rankedPageSize + idx + 1;
                    const isSelected = selectedGame.appId === game.appId;
                    const cardImg = !failedImages[game.capsuleImage]
                      ? game.capsuleImage
                      : !failedImages[game.headerImage]
                      ? game.headerImage
                      : '';

                    return (
                      <button
                        key={game.appId}
                        type="button"
                        onClick={() => handleSelectGame(game)}
                        aria-pressed={isSelected}
                        className={`group text-left rounded-xl overflow-hidden transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850] ${
                          isSelected
                            ? 'ring-2 ring-[#C86850] bg-[#232220]'
                            : 'bg-[#1E1D1C] hover:bg-[#252422]'
                        }`}
                      >
                        <div className="relative aspect-video bg-[#131312] overflow-hidden">
                          {cardImg && isAllowedSteamUrl(cardImg) ? (
                            <img
                              src={cardImg}
                              alt={game.name}
                              referrerPolicy="no-referrer"
                              onError={() => markImageFailed(cardImg)}
                              className="w-full h-full object-cover"
                            />
                          ) : (
                            <div className="w-full h-full flex items-center justify-center text-[#75706A]">
                              <Gamepad2 className="w-5 h-5" strokeWidth={1.5} />
                            </div>
                          )}
                          <div className="absolute inset-0 bg-gradient-to-t from-black/85 via-black/20 to-transparent flex items-end justify-between p-2.5">
                            <span
                              className={`font-mono tabular-nums font-medium ${
                                absoluteRank === 1
                                  ? 'text-lg text-[#F4F1EC]'
                                  : 'text-sm text-[#F4F1EC]/90'
                              }`}
                            >
                              #{absoluteRank}
                            </span>
                            <span className="text-[11px] font-mono tabular-nums text-[#F4F1EC]/90">
                              {game.priceLabel}
                            </span>
                          </div>
                        </div>

                        <div className="p-3 space-y-0.5">
                          <div className="text-[13px] font-medium text-[#F4F1EC] truncate">
                            {game.name}
                          </div>
                          <div className="text-xs text-[#A6A19B] flex items-center gap-1.5 truncate">
                            <span>
                              {game.linuxNative ? 'Linux yerel' : 'Proton'}
                            </span>
                            {game.discountPercent > 0 && (
                              <>
                                <span aria-hidden="true">·</span>
                                <span className="font-mono tabular-nums text-[#7D9B80]">
                                  -%{game.discountPercent}
                                </span>
                              </>
                            )}
                          </div>
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
          </section>

          {/* Lower Discovery Strip */}
          {discoverGames.length > 0 && (
            <section
              aria-label="Kategoriye uygun diğer trend ve yeni oyunlar"
              className="space-y-4 pt-2"
            >
              <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                <div>
                  <h2 className="text-base font-medium text-[#F4F1EC]">
                    {feedMode === 'personalized'
                      ? `${activeCategoryMeta.shortTag} kategorisindeki diğer popüler ve yeni oyunlar`
                      : 'Yeni çıkanlar ve popüler satanlar'}
                  </h2>
                  <p className="text-xs text-[#A6A19B] mt-0.5">
                    Bir oyuna tıklayarak ekran görüntülerini üst vitrine taşıyın
                  </p>
                </div>

                <div className="flex items-center gap-2 self-start sm:self-auto">
                  <div
                    role="group"
                    aria-label="Keşif listesi filtresi"
                    className="flex items-center gap-1 p-1 bg-[#1A1918] border border-white/[0.08] rounded-lg"
                  >
                    {(
                      [
                        { id: 'all', label: 'Tümü' },
                        { id: 'linux', label: 'Linux yerel' },
                        { id: 'discounted', label: 'İndirimli' },
                      ] as const
                    ).map((tab) => {
                      const active = discoverFilter === tab.id;
                      return (
                        <button
                          key={tab.id}
                          type="button"
                          onClick={() => {
                            setDiscoverFilter(tab.id);
                            setDiscoverPage(0);
                          }}
                          aria-pressed={active}
                          className={`h-7 px-2.5 rounded-[6px] text-xs transition-colors duration-150 whitespace-nowrap shrink-0 ${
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

                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      onClick={() =>
                        setDiscoverPage((p) =>
                          p <= 0 ? totalDiscoverPages - 1 : p - 1
                        )
                      }
                      disabled={totalDiscoverPages <= 1}
                      aria-label="Önceki keşif sayfası"
                      className="h-8 w-8 rounded-lg bg-[#1A1918] hover:bg-[#222120] disabled:opacity-40 border border-white/[0.08] text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
                    >
                      <ChevronLeft className="w-4 h-4" strokeWidth={1.5} />
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setDiscoverPage((p) =>
                          p >= totalDiscoverPages - 1 ? 0 : p + 1
                        )
                      }
                      disabled={totalDiscoverPages <= 1}
                      aria-label="Sonraki keşif sayfası"
                      className="h-8 w-8 rounded-lg bg-[#1A1918] hover:bg-[#222120] disabled:opacity-40 border border-white/[0.08] text-[#F4F1EC] flex items-center justify-center transition-colors duration-150"
                    >
                      <ChevronRight className="w-4 h-4" strokeWidth={1.5} />
                    </button>
                  </div>
                </div>
              </div>

              {visibleDiscoverGames.length > 0 ? (
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
                  {visibleDiscoverGames.map((game) => {
                    const isSelected = selectedGame.appId === game.appId;
                    const imgUrl = !failedImages[game.capsuleImage]
                      ? game.capsuleImage
                      : !failedImages[game.headerImage]
                      ? game.headerImage
                      : '';

                    return (
                      <button
                        key={game.appId}
                        type="button"
                        onClick={() => handleSelectGame(game)}
                        aria-pressed={isSelected}
                        className={`text-left bg-[#1A1918] hover:bg-[#21201F] border rounded-xl overflow-hidden transition-colors duration-150 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#C86850] ${
                          isSelected
                            ? 'border-[#C86850]'
                            : 'border-white/[0.08] hover:border-white/[0.16]'
                        }`}
                      >
                        <div className="aspect-video bg-[#222120] overflow-hidden">
                          {imgUrl && isAllowedSteamUrl(imgUrl) ? (
                            <img
                              src={imgUrl}
                              alt={game.name}
                              referrerPolicy="no-referrer"
                              onError={() => markImageFailed(imgUrl)}
                              className="w-full h-full object-cover"
                            />
                          ) : (
                            <div className="w-full h-full flex items-center justify-center text-[#75706A]">
                              <Gamepad2 className="w-5 h-5" strokeWidth={1.5} />
                            </div>
                          )}
                        </div>
                        <div className="p-3.5 space-y-1">
                          <div className="text-sm font-medium text-[#F4F1EC] truncate">
                            {game.name}
                          </div>
                          <div className="text-xs text-[#A6A19B] font-mono tabular-nums flex items-center justify-between gap-2">
                            <span className="font-sans text-[#75706A]">
                              {game.linuxNative ? 'Linux yerel' : 'Proton'}
                            </span>
                            <span className="flex items-center gap-1.5">
                              {game.discountPercent > 0 && (
                                <span className="text-[#7D9B80]">
                                  -%{game.discountPercent}
                                </span>
                              )}
                              <span className="text-[#F4F1EC]">
                                {game.priceLabel}
                              </span>
                            </span>
                          </div>
                        </div>
                      </button>
                    );
                  })}
                </div>
              ) : (
                <div className="py-10 px-6 bg-[#1A1918] border border-white/[0.08] rounded-xl text-center space-y-3">
                  <p className="text-xs text-[#A6A19B]">
                    Bu filtreyle eşleşen oyun bulunamadı
                  </p>
                  <button
                    type="button"
                    onClick={() => setDiscoverFilter('all')}
                    className="h-8 px-3 rounded-lg bg-[#222120] hover:bg-[#292826] border border-white/[0.08] text-xs font-medium text-[#F4F1EC]"
                  >
                    Tüm oyunları göster
                  </button>
                </div>
              )}
            </section>
          )}
        </>
      )}
    </div>
  );
};
