import express from 'express';
import type { Request, Response } from 'express';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';
import {
  decodeSteamPlainText,
  formatSteamPriceLabel,
  isAllowedSteamUrl,
} from './src/utils/steamLogic.ts';
import {
  isValidRecommendationCategory,
  RECOMMENDATION_CATEGORIES,
} from './src/utils/recommendationLogic.ts';
import type {
  RecommendationCategoryId,
  SteamGameItem,
  SteamRecommendationResponse,
  SteamTrendingResponse,
} from './src/types/clip.ts';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

const PORT = Number(process.env.BLAZE_UI_PORT || 3000);
const CACHE_TTL_MS = 15 * 60 * 1000; // 15 minutes

function getDaemonSocketPath(): string {
  const runtimeDir = process.env.XDG_RUNTIME_DIR || os.tmpdir();
  return path.join(runtimeDir, 'blaze-motion.sock');
}

function callDaemonRpc(
  payload: Record<string, unknown>,
  timeoutMs = 120_000
): Promise<{ status: string; data?: unknown; message?: string }> {
  return new Promise((resolve, reject) => {
    const sockPath = getDaemonSocketPath();
    const sock = net.createConnection(sockPath);
    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        sock.destroy();
        reject(new Error('Daemon zaman aşımına uğradı'));
      }
    }, timeoutMs);

    const done = (fn: () => void) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        sock.end();
        fn();
      }
    };

    sock.on('error', (err) => {
      done(() => reject(err));
    });

    sock.on('connect', () => {
      sock.write(JSON.stringify(payload) + '\n');
    });

    const rl = readline.createInterface({ input: sock });
    rl.on('error', (err) => {
      done(() => reject(err));
    });
    rl.once('line', (line) => {
      done(() => {
        try {
          resolve(JSON.parse(line));
        } catch (err) {
          reject(err);
        }
      });
    });
    rl.once('close', () => {
      done(() => reject(new Error('Daemon bağlantıyı kapattı')));
    });
  });
}

interface RawFeaturedItem {
  id?: number;
  type?: number;
  name?: string;
  discount_percent?: number;
  final_price?: number;
  currency?: string;
  large_capsule_image?: string;
  small_capsule_image?: string;
  header_image?: string;
  windows_available?: boolean;
  linux_available?: boolean;
}

interface EnrichedAppDetails {
  name: string;
  headerImage: string;
  priceLabel: string;
  discountPercent: number;
  screenshots: string[];
  shortDescription: string;
  genres: string[];
  linuxNative?: boolean;
}

let trendingCache: {
  expiresAt: number;
  payload: SteamTrendingResponse;
} | null = null;

const recommendationCache = new Map<
  RecommendationCategoryId,
  { expiresAt: number; items: SteamGameItem[] }
>();

const appDetailsCache = new Map<
  number,
  { expiresAt: number; details: EnrichedAppDetails }
>();

async function fetchSteamAppDetails(
  appId: number
): Promise<EnrichedAppDetails | null> {
  const now = Date.now();
  const hit = appDetailsCache.get(appId);
  if (hit && hit.expiresAt > now) {
    return hit.details;
  }

  try {
    const url = `https://store.steampowered.com/api/appdetails?appids=${appId}&cc=tr&l=turkish`;
    const res = await fetch(url, {
      headers: {
        Accept: 'application/json',
        'Accept-Language': 'tr-TR,tr;q=0.9,en;q=0.8',
      },
      signal: AbortSignal.timeout(6500),
    });
    if (!res.ok) return null;

    const json = (await res.json()) as Record<
      string,
      {
        success?: boolean;
        data?: {
          name?: string;
          header_image?: string;
          is_free?: boolean;
          price_overview?: {
            currency?: string;
            final?: number;
            discount_percent?: number;
          };
          short_description?: string;
          screenshots?: Array<{ path_full?: string; path_thumbnail?: string }>;
          genres?: Array<{ description?: string }>;
          platforms?: { linux?: boolean };
        };
      }
    >;

    const entry = json[String(appId)];
    if (!entry?.success || !entry.data) return null;

    const screenshots = (entry.data.screenshots ?? [])
      .map((s) => s.path_full ?? s.path_thumbnail ?? '')
      .filter((u): u is string => isAllowedSteamUrl(u))
      .slice(0, 6);

    const genres = (entry.data.genres ?? [])
      .map((g) => decodeSteamPlainText(g.description))
      .filter((g) => g.length > 0)
      .slice(0, 3);

    const fallbackHeader = `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/${appId}/header.jpg`;
    const headerImage = isAllowedSteamUrl(entry.data.header_image)
      ? entry.data.header_image
      : fallbackHeader;

    const priceLabel = entry.data.is_free
      ? 'Ücretsiz'
      : entry.data.price_overview
      ? formatSteamPriceLabel(
          entry.data.price_overview.final,
          entry.data.price_overview.currency
        )
      : 'Mağazada gör';

    const discountPercent =
      typeof entry.data.price_overview?.discount_percent === 'number' &&
      entry.data.price_overview.discount_percent > 0
        ? Math.min(100, Math.round(entry.data.price_overview.discount_percent))
        : 0;

    const details: EnrichedAppDetails = {
      name: decodeSteamPlainText(entry.data.name),
      headerImage,
      priceLabel,
      discountPercent,
      screenshots,
      shortDescription: decodeSteamPlainText(entry.data.short_description),
      genres,
      linuxNative: Boolean(entry.data.platforms?.linux),
    };

    if (appDetailsCache.size > 160) {
      const oldestKey = appDetailsCache.keys().next().value;
      if (oldestKey !== undefined) {
        appDetailsCache.delete(oldestKey);
      }
    }
    appDetailsCache.set(appId, {
      expiresAt: now + CACHE_TTL_MS * 2,
      details,
    });

    return details;
  } catch {
    return null;
  }
}

function normalizeRawSteamItem(
  raw: RawFeaturedItem,
  categoryTag: SteamGameItem['categoryTag']
): SteamGameItem | null {
  if (
    typeof raw.id !== 'number' ||
    !Number.isInteger(raw.id) ||
    raw.id <= 0 ||
    (raw.type !== undefined && raw.type !== 0)
  ) {
    return null;
  }

  const name = decodeSteamPlainText(raw.name);
  if (!name) return null;

  const fallbackHeader = `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/${raw.id}/header.jpg`;
  const headerImage = isAllowedSteamUrl(raw.header_image)
    ? raw.header_image
    : fallbackHeader;
  const capsuleImage = isAllowedSteamUrl(raw.large_capsule_image)
    ? raw.large_capsule_image
    : headerImage;

  return {
    appId: raw.id,
    name,
    headerImage,
    capsuleImage,
    screenshots: [capsuleImage, headerImage],
    shortDescription: '',
    genres: [],
    priceLabel: formatSteamPriceLabel(raw.final_price, raw.currency),
    discountPercent:
      typeof raw.discount_percent === 'number' && raw.discount_percent > 0
        ? Math.min(100, Math.round(raw.discount_percent))
        : 0,
    linuxNative: Boolean(raw.linux_available),
    windowsAvailable: raw.windows_available !== false,
    storeUrl: `https://store.steampowered.com/app/${raw.id}/`,
    categoryTag,
  };
}

async function loadSteamTrendingData(
  forceRefresh = false
): Promise<SteamTrendingResponse> {
  const now = Date.now();
  if (!forceRefresh && trendingCache && trendingCache.expiresAt > now) {
    return { ...trendingCache.payload, cached: true };
  }

  const endpoint =
    'https://store.steampowered.com/api/featuredcategories/?cc=tr&l=turkish';
  const res = await fetch(endpoint, {
    headers: {
      Accept: 'application/json',
      'Accept-Language': 'tr-TR,tr;q=0.9,en;q=0.8',
    },
    signal: AbortSignal.timeout(8000),
  });

  if (!res.ok) {
    throw new Error(`Steam yanıt kodu: ${res.status}`);
  }

  const data = (await res.json()) as {
    new_releases?: { items?: RawFeaturedItem[] };
    top_sellers?: { items?: RawFeaturedItem[] };
    specials?: { items?: RawFeaturedItem[] };
  };

  const seenIds = new Set<number>();
  const collected: SteamGameItem[] = [];

  const pushItems = (
    items: RawFeaturedItem[] | undefined,
    tag: SteamGameItem['categoryTag']
  ) => {
    for (const raw of items ?? []) {
      const normalized = normalizeRawSteamItem(raw, tag);
      if (!normalized || seenIds.has(normalized.appId)) continue;
      seenIds.add(normalized.appId);
      collected.push(normalized);
    }
  };

  // Prioritize trending new releases first (matching Medal's "Trending New Games"), followed by top sellers & specials
  pushItems(data.new_releases?.items, 'new_release');
  pushItems(data.top_sellers?.items, 'top_seller');
  pushItems(data.specials?.items, 'trend');

  const featured = collected.slice(0, 8);
  const discover = collected.slice(8, 20);

  // Enrich the top 6 ranked showcase games with full 1080p screenshots & descriptions
  await Promise.all(
    featured.slice(0, 6).map(async (item) => {
      const details = await fetchSteamAppDetails(item.appId);
      if (!details) return;
      if (details.screenshots.length > 0) {
        item.screenshots = details.screenshots;
      }
      if (details.shortDescription) {
        item.shortDescription = details.shortDescription;
      }
      if (details.genres.length > 0) {
        item.genres = details.genres;
      }
      if (details.linuxNative) {
        item.linuxNative = true;
      }
    })
  );

  const payload: SteamTrendingResponse = {
    fetchedAtIso: new Date().toISOString(),
    sourceUrl: 'https://store.steampowered.com/',
    cached: false,
    featured,
    discover,
  };

  trendingCache = {
    expiresAt: now + CACHE_TTL_MS,
    payload,
  };

  return payload;
}

async function loadSteamCategoryRecommendations(
  categoryId: RecommendationCategoryId,
  basedOnGame: string,
  forceRefresh = false
): Promise<SteamRecommendationResponse> {
  const catalog = RECOMMENDATION_CATEGORIES[categoryId];
  const now = Date.now();
  const excludedNorm = basedOnGame.trim().toLowerCase();

  const hit = recommendationCache.get(categoryId);
  if (!forceRefresh && hit && hit.expiresAt > now) {
    const filtered = hit.items.filter(
      (item) => item.name.toLowerCase() !== excludedNorm
    );
    return {
      fetchedAtIso: new Date().toISOString(),
      categoryId,
      categoryLabel: catalog.label,
      basedOnGame,
      cached: true,
      featured: filtered.slice(0, 8),
      discover: filtered.slice(8, 16),
    };
  }

  // 1. Discover live trending Steam games matching the category's Steam Tag IDs
  const tagParam = catalog.steamTagIds.join(',');
  const tagUrl = `https://store.steampowered.com/search/results/?tags=${tagParam}&category1=998&supportedlang=turkish&ndl=1&json=1`;

  let tagDiscoveredIds: Array<{ appId: number; fallbackName: string }> = [];
  try {
    const tagRes = await fetch(tagUrl, {
      headers: {
        Accept: 'application/json',
        'Accept-Language': 'tr-TR,tr;q=0.9,en;q=0.8',
      },
      signal: AbortSignal.timeout(7000),
    });
    if (tagRes.ok) {
      const tagJson = (await tagRes.json()) as {
        items?: Array<{ name?: string; logo?: string }>;
      };
      for (const raw of tagJson.items ?? []) {
        const match = raw.logo?.match(/\/steam\/apps\/(\d+)\//);
        if (!match) continue;
        const parsedId = Number(match[1]);
        if (Number.isInteger(parsedId) && parsedId > 0) {
          tagDiscoveredIds.push({
            appId: parsedId,
            fallbackName: decodeSteamPlainText(raw.name),
          });
        }
      }
    }
  } catch {
    tagDiscoveredIds = [];
  }

  // Merge flagship category peers first, followed by live Steam tag trending apps
  const orderedCandidateIds: Array<{ appId: number; fallbackName: string }> = [];
  const seen = new Set<number>();

  for (const id of catalog.flagshipAppIds) {
    if (!seen.has(id)) {
      seen.add(id);
      orderedCandidateIds.push({ appId: id, fallbackName: '' });
    }
  }
  for (const cand of tagDiscoveredIds) {
    if (!seen.has(cand.appId)) {
      seen.add(cand.appId);
      orderedCandidateIds.push(cand);
    }
    if (orderedCandidateIds.length >= 16) break;
  }

  // Enrich top 10 candidates with full appdetails (1080p screenshots, Turkish descriptions, prices)
  const topCandidates = orderedCandidateIds.slice(0, 10);
  const restCandidates = orderedCandidateIds.slice(10, 16);

  const enrichedTop = await Promise.all(
    topCandidates.map(async (cand): Promise<SteamGameItem | null> => {
      const details = await fetchSteamAppDetails(cand.appId);
      const name = details?.name || cand.fallbackName;
      if (!name) return null;

      const headerImage =
        details?.headerImage ||
        `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/${cand.appId}/header.jpg`;
      const capsuleImage =
        details?.screenshots[0] && cand.fallbackName === ''
          ? headerImage
          : headerImage;

      return {
        appId: cand.appId,
        name,
        headerImage,
        capsuleImage,
        screenshots:
          details && details.screenshots.length > 0
            ? details.screenshots
            : [headerImage],
        shortDescription: details?.shortDescription ?? '',
        genres: details?.genres ?? [catalog.shortTag],
        priceLabel: details?.priceLabel ?? 'Mağazada gör',
        discountPercent: details?.discountPercent ?? 0,
        linuxNative: Boolean(details?.linuxNative),
        windowsAvailable: true,
        storeUrl: `https://store.steampowered.com/app/${cand.appId}/`,
        categoryTag: 'trend',
      };
    })
  );

  const lightweightRest: SteamGameItem[] = restCandidates
    .filter((c) => c.fallbackName.length > 0)
    .map((c) => {
      const headerImage = `https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/${c.appId}/header.jpg`;
      return {
        appId: c.appId,
        name: c.fallbackName,
        headerImage,
        capsuleImage: headerImage,
        screenshots: [headerImage],
        shortDescription: '',
        genres: [catalog.shortTag],
        priceLabel: 'Mağazada gör',
        discountPercent: 0,
        linuxNative: false,
        windowsAvailable: true,
        storeUrl: `https://store.steampowered.com/app/${c.appId}/`,
        categoryTag: 'trend',
      };
    });

  const allResolved = [
    ...enrichedTop.filter((x): x is SteamGameItem => x !== null),
    ...lightweightRest,
  ];

  if (allResolved.length === 0) {
    throw new Error('Steam öneri verisi alınamadı');
  }

  recommendationCache.set(categoryId, {
    expiresAt: now + CACHE_TTL_MS,
    items: allResolved,
  });

  const filtered = allResolved.filter(
    (item) => item.name.toLowerCase() !== excludedNorm
  );

  return {
    fetchedAtIso: new Date().toISOString(),
    categoryId,
    categoryLabel: catalog.label,
    basedOnGame,
    cached: false,
    featured: filtered.slice(0, 8),
    discover: filtered.slice(8, 16),
  };
}

async function startServer(): Promise<void> {
  const app = express();
  app.disable('x-powered-by');
  app.use(express.json({ limit: '64kb' }));

  // ---- Local Rust Daemon RPC Bridge (localhost only) ----
  app.post('/api/daemon/rpc', async (req: Request, res: Response) => {
    const body = req.body;
    if (!body || typeof body !== 'object' || typeof body.cmd !== 'string') {
      res.status(400).json({ status: 'error', message: 'Geçersiz RPC isteği' });
      return;
    }
    if (body.cmd === 'subscribe') {
      res.status(400).json({ status: 'error', message: 'Olaylar için /api/daemon/events kullanın' });
      return;
    }
    try {
      const reply = await callDaemonRpc(body as Record<string, unknown>);
      res.json(reply);
    } catch (err) {
      const code = (err as NodeJS.ErrnoException)?.code;
      const offline = code === 'ENOENT' || code === 'ECONNREFUSED';
      res.status(503).json({
        status: 'error',
        daemonOffline: offline,
        message: offline
          ? 'blaze-motiond arka plan servisi çalışmıyor'
          : String((err as Error)?.message ?? err),
      });
    }
  });

  app.get('/api/daemon/events', (req: Request, res: Response) => {
    res.setHeader('Content-Type', 'text/event-stream');
    res.setHeader('Cache-Control', 'no-cache');
    res.setHeader('Connection', 'keep-alive');
    res.flushHeaders?.();

    const sock = net.createConnection(getDaemonSocketPath());
    let firstLine = true;

    sock.on('connect', () => {
      sock.write('{"cmd":"subscribe"}\n');
    });

    const rl = readline.createInterface({ input: sock });
    rl.on('error', () => {
      if (!res.writableEnded) {
        res.write(`event: offline\ndata: {"daemonOffline":true}\n\n`);
        res.end();
      }
    });
    rl.on('line', (line) => {
      if (firstLine) {
        firstLine = false;
        res.write(`event: connected\ndata: ${line}\n\n`);
        return;
      }
      res.write(`event: daemon\ndata: ${line}\n\n`);
    });

    sock.on('error', () => {
      if (!res.writableEnded) {
        res.write(`event: offline\ndata: {"daemonOffline":true}\n\n`);
        res.end();
      }
    });

    sock.on('close', () => {
      if (!res.writableEnded) {
        res.write(`event: offline\ndata: {"daemonOffline":true}\n\n`);
        res.end();
      }
    });

    req.on('close', () => {
      rl.close();
      sock.destroy();
    });
  });

  app.get('/api/media/:id', async (req: Request, res: Response) => {
    const id = String(req.params.id ?? '');
    if (!/^[A-Za-z0-9_-]{1,128}$/.test(id)) {
      res.status(400).send('Geçersiz klip kimliği');
      return;
    }
    try {
      const statusReply = await callDaemonRpc({ cmd: 'status' }, 5000);
      const clipsDir = (statusReply.data as { clips_dir?: string } | undefined)?.clips_dir;
      if (!clipsDir) {
        res.status(503).send('Klip dizini alınamadı');
        return;
      }
      const exts: Array<[string, string]> = [
        ['mp4', 'video/mp4'],
        ['mkv', 'video/x-matroska'],
        ['webm', 'video/webm'],
      ];
      let found: { filePath: string; mime: string } | null = null;
      for (const [ext, mime] of exts) {
        const candidate = path.join(clipsDir, `${id}.${ext}`);
        try {
          const st = fs.lstatSync(candidate);
          if (st.isFile()) {
            found = { filePath: candidate, mime };
            break;
          }
        } catch {
          // try next
        }
      }
      if (!found) {
        res.status(404).send('Klip dosyası bulunamadı');
        return;
      }
      const stat = fs.statSync(found.filePath);
      const total = stat.size;
      const range = req.headers.range;
      res.setHeader('Accept-Ranges', 'bytes');
      res.setHeader('Content-Type', found.mime);

      const pipeFile = (opts?: { start: number; end: number }) => {
        const stream = fs.createReadStream(found!.filePath, opts);
        req.on('close', () => stream.destroy());
        stream.on('error', () => {
          if (!res.headersSent) {
            res.status(500).end();
          } else if (!res.writableEnded) {
            res.end();
          }
        });
        stream.pipe(res);
      };

      if (range) {
        const m = /^bytes=(\d*)-(\d*)$/.exec(range);
        if (!m || (!m[1] && !m[2])) {
          res.status(416).setHeader('Content-Range', `bytes */${total}`).end();
          return;
        }
        let start: number;
        let end: number;
        if (!m[1] && m[2]) {
          // Suffix range: last N bytes
          const suffix = Number(m[2]);
          if (suffix <= 0) {
            res.status(416).setHeader('Content-Range', `bytes */${total}`).end();
            return;
          }
          start = Math.max(0, total - suffix);
          end = total - 1;
        } else {
          start = Number(m[1]);
          end = m[2] ? Math.min(Number(m[2]), total - 1) : total - 1;
        }
        if (start >= total || start > end) {
          res.status(416).setHeader('Content-Range', `bytes */${total}`).end();
          return;
        }
        res.status(206);
        res.setHeader('Content-Range', `bytes ${start}-${end}/${total}`);
        res.setHeader('Content-Length', end - start + 1);
        pipeFile({ start, end });
      } else {
        res.setHeader('Content-Length', total);
        pipeFile();
      }
    } catch {
      res.status(503).send('Daemon erişilemiyor');
    }
  });

  app.get('/api/thumb/:id', async (req: Request, res: Response) => {
    const id = String(req.params.id ?? '');
    if (!/^[A-Za-z0-9_-]{1,128}$/.test(id)) {
      res.status(400).send('Geçersiz klip kimliği');
      return;
    }
    try {
      const statusReply = await callDaemonRpc({ cmd: 'status' }, 5000);
      const clipsDir = (statusReply.data as { clips_dir?: string } | undefined)?.clips_dir;
      if (!clipsDir) {
        res.status(503).send('Klip dizini alınamadı');
        return;
      }
      const thumbPath = path.join(clipsDir, `${id}.jpg`);
      let st: fs.Stats;
      try {
        st = fs.lstatSync(thumbPath);
      } catch {
        res.status(404).send('Küçük resim yok');
        return;
      }
      if (!st.isFile()) {
        res.status(404).send('Küçük resim yok');
        return;
      }
      res.setHeader('Content-Type', 'image/jpeg');
      res.setHeader('Content-Length', st.size);
      const stream = fs.createReadStream(thumbPath);
      req.on('close', () => stream.destroy());
      stream.on('error', () => {
        if (!res.headersSent) res.status(500).end();
        else if (!res.writableEnded) res.end();
      });
      stream.pipe(res);
    } catch {
      res.status(503).send('Daemon erişilemiyor');
    }
  });

  app.get('/api/steam/trending', async (req: Request, res: Response) => {
    try {
      const force = req.query.refresh === '1';
      const data = await loadSteamTrendingData(force);
      res.setHeader('Cache-Control', 'private, max-age=120');
      res.json(data);
    } catch {
      res.status(503).json({
        offline: true,
        error: 'İnternete bağlı değilsiniz veya Steam mağazasına şu an ulaşılamıyor',
      });
    }
  });

  app.get('/api/steam/recommendations', async (req: Request, res: Response) => {
    const rawCat = req.query.category;
    const categoryId: RecommendationCategoryId = isValidRecommendationCategory(
      rawCat
    )
      ? rawCat
      : 'open-world';
    const basedOnGame =
      typeof req.query.basedOn === 'string'
        ? decodeSteamPlainText(req.query.basedOn).slice(0, 80)
        : 'Forza Horizon 4';
    const force = req.query.refresh === '1';

    try {
      const data = await loadSteamCategoryRecommendations(
        categoryId,
        basedOnGame,
        force
      );
      res.setHeader('Cache-Control', 'private, max-age=120');
      res.json(data);
    } catch {
      res.status(503).json({
        offline: true,
        error: 'İnternete bağlı değilsiniz veya Steam öneri servisine ulaşılamıyor',
      });
    }
  });

  app.get('/api/steam/game/:appid', async (req: Request, res: Response) => {
    const rawId = String(req.params.appid ?? '');
    if (!/^[1-9]\d{0,8}$/.test(rawId)) {
      res.status(400).json({ error: 'Geçersiz oyun kimliği' });
      return;
    }

    const appId = Number(rawId);
    const details = await fetchSteamAppDetails(appId);
    if (!details) {
      res.status(503).json({
        offline: true,
        error: 'Oyun ayrıntıları alınamadı',
      });
      return;
    }

    res.setHeader('Cache-Control', 'private, max-age=300');
    res.json({ appId, ...details });
  });

  const isProd = process.env.NODE_ENV === 'production';

  if (!isProd) {
    const { createServer: createViteServer } = await import('vite');
    const vite = await createViteServer({
      server: { middlewareMode: true },
      appType: 'spa',
    });
    app.use(vite.middlewares);
  } else {
    const distPath = path.resolve(__dirname, 'dist');
    app.use(express.static(distPath));
    app.get('*', (_req: Request, res: Response) => {
      const indexHtml = path.resolve(distPath, 'index.html');
      if (fs.existsSync(indexHtml)) {
        res.sendFile(indexHtml);
      } else {
        res.status(404).send('Derleme çıktısı bulunamadı');
      }
    });
  }

  app.listen(PORT, '127.0.0.1', () => {
    console.log(`Blaze Motion server listening on http://127.0.0.1:${PORT}`);
  });
}

startServer();
