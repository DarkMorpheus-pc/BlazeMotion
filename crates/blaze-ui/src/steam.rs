//! Native Rust Steam Store proxy for the Tauri desktop app (no Node.js needed).
//! Cached for 15 minutes in memory; strictly invoked only when the user/UI is idle.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const TIMEOUT: Duration = Duration::from_secs(7);
const MAX_DETAILS_CACHE: usize = 160;

const ALLOWED_HOSTS: &[&str] = &[
    "shared.akamai.steamstatic.com",
    "shared.fastly.steamstatic.com",
    "shared.cloudflare.steamstatic.com",
    "fastly.steamstatic.com",
    "cdn.akamai.steamstatic.com",
    "cdn.cloudflare.steamstatic.com",
    "steamcdn-a.akamaihd.net",
    "store.steampowered.com",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamGameItem {
    pub app_id: u32,
    pub name: String,
    pub header_image: String,
    pub capsule_image: String,
    pub screenshots: Vec<String>,
    pub short_description: String,
    pub genres: Vec<String>,
    pub price_label: String,
    pub discount_percent: u32,
    pub linux_native: bool,
    pub windows_available: bool,
    pub store_url: String,
    pub category_tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamTrendingResponse {
    pub fetched_at_iso: String,
    pub source_url: String,
    pub cached: bool,
    pub featured: Vec<SteamGameItem>,
    pub discover: Vec<SteamGameItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamRecommendationResponse {
    pub fetched_at_iso: String,
    pub category_id: String,
    pub category_label: String,
    pub based_on_game: String,
    pub cached: bool,
    pub featured: Vec<SteamGameItem>,
    pub discover: Vec<SteamGameItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichedAppDetails {
    pub app_id: u32,
    pub name: String,
    pub header_image: String,
    pub price_label: String,
    pub discount_percent: u32,
    pub screenshots: Vec<String>,
    pub short_description: String,
    pub genres: Vec<String>,
    pub linux_native: bool,
}

#[derive(Default)]
struct Cache {
    trending: Option<(Instant, SteamTrendingResponse)>,
    recs: HashMap<String, (Instant, Vec<SteamGameItem>)>,
    details: HashMap<u32, (Instant, EnrichedAppDetails)>,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(Cache::default()))
}

fn iso_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_iso_utc(secs)
}

fn format_iso_utc(unix_secs: u64) -> String {
    unsafe {
        let t = unix_secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::gmtime_r(&t, &mut tm);
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

fn is_allowed_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    ALLOWED_HOSTS.iter().any(|h| h.eq_ignore_ascii_case(host))
}

fn clean_text(raw: &str) -> String {
    // Strip simple HTML tags (<br>, <b>, etc.) before entity decoding.
    let mut no_tags = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                no_tags.push(' ');
            }
            _ if !in_tag => no_tags.push(ch),
            _ => {}
        }
    }
    no_tags
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_price(cents: Option<u64>, currency: Option<&str>, is_free: bool) -> String {
    if is_free {
        return "Ücretsiz".into();
    }
    let Some(c) = cents else { return "Mağazada gör".into() };
    if c == 0 {
        return "Ücretsiz".into();
    }
    let amount = (c as f64) / 100.0;
    match currency.unwrap_or("USD") {
        "USD" => format!("${amount:.2}"),
        "EUR" => format!("€{amount:.2}"),
        "TRY" => format!("{amount:.2} TL"),
        other => format!("{amount:.2} {other}"),
    }
}

fn get_json(url: &str) -> Result<Value, String> {
    let resp = ureq::get(url)
        .timeout(TIMEOUT)
        .set("Accept", "application/json")
        .set("Accept-Language", "tr-TR,tr;q=0.9,en;q=0.8")
        .set("User-Agent", "BlazeMotion/0.1")
        .call()
        .map_err(|e| format!("Steam isteği başarısız: {e}"))?;
    resp.into_json::<Value>().map_err(|e| format!("Steam JSON hatası: {e}"))
}

pub fn fetch_game_details(app_id: u32) -> Result<EnrichedAppDetails, String> {
    if let Some((exp, d)) = cache().lock().unwrap().details.get(&app_id) {
        if *exp > Instant::now() {
            return Ok(d.clone());
        }
    }
    let url = format!("https://store.steampowered.com/api/appdetails?appids={app_id}&cc=tr&l=turkish");
    let json = get_json(&url)?;
    let entry = json.get(app_id.to_string()).ok_or("Oyun ayrıntısı bulunamadı")?;
    if entry.get("success").and_then(Value::as_bool) != Some(true) {
        return Err("Oyun ayrıntısı alınamadı".into());
    }
    let data = entry.get("data").ok_or("Eksik oyun verisi")?;
    let name = clean_text(data.get("name").and_then(Value::as_str).unwrap_or(""));
    let header = data.get("header_image").and_then(Value::as_str).unwrap_or("");
    let header_image = if is_allowed_url(header) {
        header.to_string()
    } else {
        format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg")
    };
    let screenshots: Vec<String> = data
        .get("screenshots")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.get("path_full").or_else(|| s.get("path_thumbnail")).and_then(Value::as_str))
                .filter(|u| is_allowed_url(u))
                .take(6)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let genres: Vec<String> = data
        .get("genres")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g.get("description").and_then(Value::as_str))
                .map(clean_text)
                .filter(|s| !s.is_empty())
                .take(4)
                .collect()
        })
        .unwrap_or_default();
    let is_free = data.get("is_free").and_then(Value::as_bool).unwrap_or(false);
    let po = data.get("price_overview");
    let price_label = format_price(
        po.and_then(|p| p.get("final")).and_then(Value::as_u64),
        po.and_then(|p| p.get("currency")).and_then(Value::as_str),
        is_free,
    );
    let discount_percent = po
        .and_then(|p| p.get("discount_percent"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let short_description = clean_text(data.get("short_description").and_then(Value::as_str).unwrap_or(""));
    let linux_native = data
        .get("platforms")
        .and_then(|p| p.get("linux"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let out = EnrichedAppDetails {
        app_id,
        name,
        header_image,
        price_label,
        discount_percent,
        screenshots,
        short_description,
        genres,
        linux_native,
    };
    {
        let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
        if c.details.len() >= MAX_DETAILS_CACHE {
            let now = Instant::now();
            c.details.retain(|_, (exp, _)| *exp > now);
            if c.details.len() >= MAX_DETAILS_CACHE {
                c.details.clear();
            }
        }
        c.details.insert(app_id, (Instant::now() + CACHE_TTL, out.clone()));
    }
    Ok(out)
}

fn parse_featured_bucket(bucket: Option<&Value>, tag: &str, seen: &mut HashSet<u32>, out: &mut Vec<SteamGameItem>) {
    let Some(items) = bucket.and_then(|b| b.get("items")).and_then(Value::as_array) else { return };
    for raw in items {
        let Some(id) = raw.get("id").and_then(Value::as_u64).map(|v| v as u32) else { continue };
        if id == 0 || !seen.insert(id) {
            continue;
        }
        let name = clean_text(raw.get("name").and_then(Value::as_str).unwrap_or(""));
        if name.is_empty() {
            continue;
        }
        let cap = raw
            .get("large_capsule_image")
            .or_else(|| raw.get("header_image"))
            .or_else(|| raw.get("small_capsule_image"))
            .and_then(Value::as_str)
            .filter(|u| is_allowed_url(u))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/header.jpg"));
        let final_price = raw.get("final_price").and_then(Value::as_u64);
        let currency = raw.get("currency").and_then(Value::as_str);
        let discount = raw.get("discount_percent").and_then(Value::as_u64).unwrap_or(0) as u32;
        out.push(SteamGameItem {
            app_id: id,
            name,
            header_image: cap.clone(),
            capsule_image: cap,
            screenshots: Vec::new(),
            short_description: String::new(),
            genres: Vec::new(),
            price_label: format_price(final_price, currency, final_price == Some(0)),
            discount_percent: discount,
            linux_native: raw.get("linux_available").and_then(Value::as_bool).unwrap_or(false),
            windows_available: raw.get("windows_available").and_then(Value::as_bool).unwrap_or(true),
            store_url: format!("https://store.steampowered.com/app/{id}/"),
            category_tag: tag.into(),
        });
    }
}

pub fn load_trending(force: bool) -> Result<SteamTrendingResponse, String> {
    if !force {
        if let Some((exp, payload)) = &cache().lock().unwrap().trending {
            if *exp > Instant::now() {
                let mut hit = payload.clone();
                hit.cached = true;
                return Ok(hit);
            }
        }
    }
    let json = get_json("https://store.steampowered.com/api/featuredcategories?cc=tr&l=turkish")?;
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    parse_featured_bucket(json.get("top_sellers"), "top_seller", &mut seen, &mut all);
    parse_featured_bucket(json.get("new_releases"), "new_release", &mut seen, &mut all);
    parse_featured_bucket(json.get("specials"), "trend", &mut seen, &mut all);

    // Enrich top 6 for crisp hero screenshots
    for item in all.iter_mut().take(6) {
        if let Ok(d) = fetch_game_details(item.app_id) {
            item.screenshots = d.screenshots;
            item.short_description = d.short_description;
            item.genres = d.genres;
            item.linux_native = d.linux_native;
            if !d.header_image.is_empty() {
                item.header_image = d.header_image;
            }
        }
    }

    let featured = all.iter().take(8).cloned().collect();
    let discover = all.iter().skip(8).take(16).cloned().collect();
    let payload = SteamTrendingResponse {
        fetched_at_iso: iso_now(),
        source_url: "https://store.steampowered.com/api/featuredcategories".into(),
        cached: false,
        featured,
        discover,
    };
    cache().lock().unwrap().trending = Some((Instant::now() + CACHE_TTL, payload.clone()));
    Ok(payload)
}

fn category_meta(id: &str) -> (&'static str, &'static str, &'static [u32]) {
    match id {
        "tactical-fps" => ("tactical-fps", "Taktiksel nişancı ve rekabetçi FPS", &[2073850, 359550, 2507950, 1172470, 730, 578080]),
        "souls-arpg" => ("souls-arpg", "Aksiyon RYO ve karanlık fantezi", &[2358720, 1627720, 814380, 374320, 1245620, 292030]),
        "sim-racing" => ("sim-racing", "Pist yarışı ve sürüş simülasyonu", &[3058630, 284160, 2373450, 1066890, 805550, 244210]),
        "strategy-moba" => ("strategy-moba", "Takım stratejisi ve MOBA", &[1466860, 1142710, 289070, 386360, 570, 813780]),
        _ => ("open-world", "Açık dünya ve serbest keşif", &[1551360, 2537590, 3240220, 1091500, 1174180, 227300]),
    }
}

pub fn load_recommendations(
    category_id: &str,
    based_on_game: &str,
    force: bool,
) -> Result<SteamRecommendationResponse, String> {
    let (cat_id, cat_label, app_ids) = category_meta(category_id);
    if !force {
        if let Some((exp, items)) = cache().lock().unwrap().recs.get(cat_id) {
            if *exp > Instant::now() {
                return Ok(SteamRecommendationResponse {
                    fetched_at_iso: iso_now(),
                    category_id: cat_id.into(),
                    category_label: cat_label.into(),
                    based_on_game: based_on_game.into(),
                    cached: true,
                    featured: items.iter().take(6).cloned().collect(),
                    discover: items.iter().skip(6).cloned().collect(),
                });
            }
        }
    }

    let mut items = Vec::new();
    for &app_id in app_ids {
        if let Ok(d) = fetch_game_details(app_id) {
            items.push(SteamGameItem {
                app_id,
                name: d.name,
                header_image: d.header_image.clone(),
                capsule_image: d.header_image,
                screenshots: d.screenshots,
                short_description: d.short_description,
                genres: d.genres,
                price_label: d.price_label,
                discount_percent: d.discount_percent,
                linux_native: d.linux_native,
                windows_available: true,
                store_url: format!("https://store.steampowered.com/app/{app_id}/"),
                category_tag: "trend".into(),
            });
        }
    }
    if items.is_empty() {
        return Err("İnternete bağlı değilsiniz veya Steam öneri servisine ulaşılamıyor".into());
    }
    cache()
        .lock()
        .unwrap()
        .recs
        .insert(cat_id.to_string(), (Instant::now() + CACHE_TTL, items.clone()));

    Ok(SteamRecommendationResponse {
        fetched_at_iso: iso_now(),
        category_id: cat_id.into(),
        category_label: cat_label.into(),
        based_on_game: based_on_game.into(),
        cached: false,
        featured: items.iter().take(6).cloned().collect(),
        discover: items.iter().skip(6).cloned().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_now_is_rfc3339_utc() {
        assert_eq!(format_iso_utc(0), "1970-01-01T00:00:00Z");
        let now = iso_now();
        assert!(now.ends_with('Z') && now.contains('T') && now.len() == 20, "bad iso: {now}");
    }

    #[test]
    fn allowlist_and_html_cleaning() {
        assert!(is_allowed_url("https://shared.akamai.steamstatic.com/a.jpg"));
        assert!(is_allowed_url("https://steamcdn-a.akamaihd.net/steam/apps/730/header.jpg"));
        assert!(!is_allowed_url("http://shared.akamai.steamstatic.com/a.jpg"));
        assert!(!is_allowed_url("https://evil.example.com/a.jpg"));
        assert_eq!(clean_text("<b>Hello</b> &amp; &quot;Blaze&quot;<br>World"), "Hello & \"Blaze\" World");
        assert_eq!(format_price(Some(1999), Some("USD"), false), "$19.99");
        assert_eq!(format_price(None, None, true), "Ücretsiz");
    }
}
