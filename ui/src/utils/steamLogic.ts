import type { AmbientRgbColor } from '../types/clip';

const ALLOWED_STEAM_HOSTS = new Set([
  'store.steampowered.com',
  'shared.akamai.steamstatic.com',
  'shared.fastly.steamstatic.com',
  'fastly.steamstatic.com',
  'cdn.cloudflare.steamstatic.com',
  'cdn.akamai.steamstatic.com',
  'steamcdn-a.akamaihd.net',
  'shared.cloudflare.steamstatic.com',
]);

/**
 * Validates that an external URL uses HTTPS and belongs to an official Valve/Steam CDN or storefront host.
 */
export function isAllowedSteamUrl(rawUrl: unknown): rawUrl is string {
  if (typeof rawUrl !== 'string' || rawUrl.trim().length === 0) {
    return false;
  }
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol !== 'https:') {
      return false;
    }
    return ALLOWED_STEAM_HOSTS.has(parsed.hostname.toLowerCase());
  } catch {
    return false;
  }
}

/**
 * Converts Steam storefront description strings (which may include HTML entities or tags)
 * into clean single-paragraph plain text for safe React text rendering.
 */
export function decodeSteamPlainText(raw: unknown): string {
  if (typeof raw !== 'string') return '';
  return raw
    .replace(/<[^>]*>/g, ' ')
    .replace(/&nbsp;/gi, ' ')
    .replace(/&quot;/gi, '"')
    .replace(/&#39;|&apos;/gi, "'")
    .replace(/&lt;/gi, '<')
    .replace(/&gt;/gi, '>')
    .replace(/&amp;/gi, '&')
    .replace(/\s+/g, ' ')
    .trim();
}

/**
 * Formats Steam API integer price values (in minor currency units / cents) into concise tabular price labels.
 */
export function formatSteamPriceLabel(
  finalPriceMinor: unknown,
  currency: unknown
): string {
  if (typeof finalPriceMinor !== 'number' || !Number.isFinite(finalPriceMinor)) {
    return 'Mağazada gör';
  }
  if (finalPriceMinor <= 0) {
    return 'Ücretsiz';
  }
  const major = (finalPriceMinor / 100).toFixed(2);
  const curr = typeof currency === 'string' ? currency.toUpperCase() : 'USD';
  if (curr === 'USD') return `$${major}`;
  if (curr === 'TRY') return `${major} TL`;
  if (curr === 'EUR') return `€${major}`;
  return `${major} ${curr}`;
}

function clampChannel(v: number): number {
  return Math.max(0, Math.min(255, Math.round(v)));
}

/**
 * Harmonizes an extracted RGB color so it produces a warm, organic exterior ambient bleed
 * on dark graphite (#131312) without blinding neon clipping or muddy black invisibility.
 */
export function harmonizeAmbientColor(color: AmbientRgbColor): AmbientRgbColor {
  const maxC = Math.max(color.r, color.g, color.b);
  const minC = Math.min(color.r, color.g, color.b);
  const spread = maxC - minC;

  let r = color.r;
  let g = color.g;
  let b = color.b;

  // Lift overly dark samples so the ambient bleed remains perceptible outside the dark frame
  if (maxC < 95 && maxC > 0) {
    const scale = 125 / maxC;
    r *= scale;
    g *= scale;
    b *= scale;
  } else if (maxC === 0) {
    return { r: 200, g: 104, b: 80 };
  }

  // Soften hyper-saturated neon peaks slightly toward warm organic light
  if (spread > 185) {
    const mid = (r + g + b) / 3;
    r = r * 0.84 + mid * 0.16;
    g = g * 0.84 + mid * 0.16;
    b = b * 0.84 + mid * 0.16;
  }

  return {
    r: clampChannel(r),
    g: clampChannel(g),
    b: clampChannel(b),
  };
}

/**
 * Deterministic fallback ambient color pair before canvas pixel sampling completes.
 */
export function deriveFallbackAmbientPair(
  appId: number,
  name: string
): { primary: AmbientRgbColor; secondary: AmbientRgbColor } {
  const palettes: Array<{ primary: AmbientRgbColor; secondary: AmbientRgbColor }> = [
    { primary: { r: 200, g: 104, b: 80 }, secondary: { r: 142, g: 82, b: 108 } },
    { primary: { r: 112, g: 148, b: 178 }, secondary: { r: 84, g: 116, b: 132 } },
    { primary: { r: 196, g: 126, b: 78 }, secondary: { r: 120, g: 92, b: 76 } },
    { primary: { r: 132, g: 158, b: 114 }, secondary: { r: 88, g: 122, b: 108 } },
    { primary: { r: 178, g: 98, b: 118 }, secondary: { r: 116, g: 88, b: 142 } },
  ];
  let hash = Math.abs(Math.trunc(appId));
  for (let i = 0; i < name.length; i += 1) {
    hash = (hash * 31 + name.charCodeAt(i)) >>> 0;
  }
  return palettes[hash % palettes.length];
}

/**
 * Extracts primary (left/upper artwork weight) and secondary (right/lower artwork weight)
 * dominant colors from an RGBA pixel buffer (e.g. 32x32 offscreen canvas ImageData.data).
 */
export function extractDominantAmbientPairFromRgba(
  rgba: ArrayLike<number>,
  fallbackAppId = 730,
  fallbackName = 'Steam'
): { primary: AmbientRgbColor; secondary: AmbientRgbColor } {
  if (!rgba || rgba.length < 16) {
    return deriveFallbackAmbientPair(fallbackAppId, fallbackName);
  }

  const totalPixels = Math.floor(rgba.length / 4);
  const halfPoint = Math.floor(totalPixels / 2);

  let r1 = 0;
  let g1 = 0;
  let b1 = 0;
  let w1 = 0;

  let r2 = 0;
  let g2 = 0;
  let b2 = 0;
  let w2 = 0;

  for (let p = 0; p < totalPixels; p += 1) {
    const idx = p * 4;
    const r = rgba[idx];
    const g = rgba[idx + 1];
    const b = rgba[idx + 2];
    const a = rgba[idx + 3];

    if (a < 180) continue;

    const maxC = Math.max(r, g, b);
    const minC = Math.min(r, g, b);
    const lum = 0.299 * r + 0.587 * g + 0.114 * b;

    // Skip near-black letterbox bars and blown-out pure white highlights
    if (lum < 24 || lum > 242) continue;

    const chroma = maxC - minC;
    // Weight chromatic pixels higher than flat gray pixels so artwork hues lead the bleed
    const weight = 1 + (chroma / 255) * 3.5;

    if (p < halfPoint) {
      r1 += r * weight;
      g1 += g * weight;
      b1 += b * weight;
      w1 += weight;
    } else {
      r2 += r * weight;
      g2 += g * weight;
      b2 += b * weight;
      w2 += weight;
    }
  }

  if (w1 === 0 && w2 === 0) {
    return deriveFallbackAmbientPair(fallbackAppId, fallbackName);
  }

  const rawPrimary: AmbientRgbColor =
    w1 > 0
      ? { r: r1 / w1, g: g1 / w1, b: b1 / w1 }
      : { r: r2 / w2, g: g2 / w2, b: b2 / w2 };

  const rawSecondary: AmbientRgbColor =
    w2 > 0
      ? { r: r2 / w2, g: g2 / w2, b: b2 / w2 }
      : rawPrimary;

  return {
    primary: harmonizeAmbientColor(rawPrimary),
    secondary: harmonizeAmbientColor(rawSecondary),
  };
}

/**
 * Generates a clean Linux binary / Proton executable identifier when adding a Steam game to Blaze Motion's watched processes.
 */
export function buildSuggestedProcessBinary(
  gameName: string,
  linuxNative: boolean
): string {
  const slug = gameName
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 24);
  const base = slug || 'steam_app';
  return linuxNative ? `${base}.x86_64` : `${base}.exe`;
}
