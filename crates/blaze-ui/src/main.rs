//! Blaze Motion — Native Tauri 2 Desktop Application ("Capture the moment with Blaze!").
//!
//! Embeds the React studio (`ui/dist`) directly, talks to `blaze-motiond` over
//! its private Unix socket, streams live Niri/clip events into the WebView,
//! serves local clip media via async `blazemedia://` (O_NOFOLLOW + capped chunks),
//! and enforces the zero-FPS-drop in-game gate on Steam network commands.

mod steam;

use blaze_core::clips;
use blaze_core::config::{self, Config};
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::http::{header, Request as HttpRequest, Response as HttpResponse, StatusCode};
use tauri::{AppHandle, Emitter};

/// Hard per-response memory cap for `blazemedia://` (prevents OOM on multi-GB clips).
const MAX_MEDIA_CHUNK: u64 = 4 * 1024 * 1024;
const CLIPS_DIR_CACHE_TTL: Duration = Duration::from_secs(5);

static IN_GAME: AtomicBool = AtomicBool::new(false);
static CLIPS_DIR_CACHE: OnceLock<Mutex<Option<(Instant, PathBuf)>>> = OnceLock::new();

fn clips_dir_cache() -> &'static Mutex<Option<(Instant, PathBuf)>> {
    CLIPS_DIR_CACHE.get_or_init(|| Mutex::new(None))
}

fn call_daemon_sync(payload: &Value) -> Value {
    let sock_path = config::socket_path();
    let mut stream = match UnixStream::connect(&sock_path) {
        Ok(s) => s,
        Err(_) => {
            return json!({
                "status": "error",
                "daemonOffline": true,
                "message": "blaze-motiond arka plan servisi çalışmıyor"
            });
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let line = match serde_json::to_string(payload) {
        Ok(s) => s,
        Err(e) => return json!({ "status": "error", "message": e.to_string() }),
    };
    if writeln!(stream, "{line}").is_err() {
        return json!({
            "status": "error",
            "daemonOffline": true,
            "message": "blaze-motiond bağlantısı koptu"
        });
    }
    let mut reader = BufReader::new(stream);
    let mut buf = String::new();
    match reader.read_line(&mut buf) {
        Ok(0) | Err(_) => json!({
            "status": "error",
            "daemonOffline": true,
            "message": "blaze-motiond yanıt vermedi"
        }),
        Ok(_) => serde_json::from_str(&buf).unwrap_or_else(|e| {
            json!({ "status": "error", "message": format!("Geçersiz daemon yanıtı: {e}") })
        }),
    }
}

/// Start sibling `blaze-motiond` cleanly if not running yet, and reap it in a watcher thread.
fn ensure_daemon_running() {
    let sock = config::socket_path();
    if UnixStream::connect(&sock).is_ok() {
        return;
    }
    let daemon_bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("blaze-motiond")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from("blaze-motiond"));
    if let Ok(mut child) = Command::new(daemon_bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        let _ = std::thread::Builder::new()
            .name("daemon-reap".into())
            .spawn(move || {
                let _ = child.wait();
            });
    }
}

fn sync_in_game_and_clips_dir_from_status() {
    let reply = call_daemon_sync(&json!({ "cmd": "status" }));
    if let Some(data) = reply.get("data") {
        if let Some(in_game) = data.get("in_game").and_then(Value::as_bool) {
            IN_GAME.store(in_game, Ordering::Relaxed);
        }
        if let Some(dir) = data.get("clips_dir").and_then(Value::as_str) {
            *clips_dir_cache().lock().unwrap_or_else(|e| e.into_inner()) =
                Some((Instant::now() + CLIPS_DIR_CACHE_TTL, PathBuf::from(dir)));
        }
    }
}

fn spawn_event_bridge(app: AppHandle) {
    std::thread::Builder::new()
        .name("daemon-events".into())
        .spawn(move || {
            let mut last_online: Option<bool> = None;
            loop {
                let sock_path = config::socket_path();
                match UnixStream::connect(&sock_path) {
                    Ok(mut s) => {
                        let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
                        if writeln!(s, r#"{{"cmd":"subscribe"}}"#).is_ok() {
                            let mut reader = BufReader::new(s);
                            let mut first = String::new();
                            if reader.read_line(&mut first).unwrap_or(0) > 0 {
                                sync_in_game_and_clips_dir_from_status();
                                if last_online != Some(true) {
                                    last_online = Some(true);
                                    let _ = app.emit("daemon-status", true);
                                }
                                let mut line = String::new();
                                loop {
                                    line.clear();
                                    match reader.read_line(&mut line) {
                                        Ok(0) | Err(_) => break,
                                        Ok(_) => {
                                            if let Ok(ev) = serde_json::from_str::<Value>(&line) {
                                                match ev.get("type").and_then(Value::as_str) {
                                                    Some("game_started") => IN_GAME.store(true, Ordering::Relaxed),
                                                    Some("game_exited") => IN_GAME.store(false, Ordering::Relaxed),
                                                    Some("config_updated") => {
                                                        *clips_dir_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
                                                    }
                                                    _ => {}
                                                }
                                                let _ = app.emit("daemon-event", ev);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if last_online != Some(false) {
                            last_online = Some(false);
                            let _ = app.emit("daemon-status", false);
                        }
                    }
                    Err(_) => {
                        if last_online != Some(false) {
                            last_online = Some(false);
                            let _ = app.emit("daemon-status", false);
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .ok();
}

fn ensure_not_in_game() -> Result<(), String> {
    if IN_GAME.load(Ordering::Relaxed) {
        return Err("Oyun açıkken FPS koruması için Steam isteği engellendi".into());
    }
    Ok(())
}

#[tauri::command]
async fn daemon_rpc(payload: Value) -> Result<Value, String> {
    if payload.get("cmd").and_then(Value::as_str) == Some("subscribe") {
        return Err("subscribe handled via events".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let reply = call_daemon_sync(&payload);
        if payload.get("cmd").and_then(Value::as_str) == Some("status") {
            if let Some(in_game) = reply.get("data").and_then(|d| d.get("in_game")).and_then(Value::as_bool) {
                IN_GAME.store(in_game, Ordering::Relaxed);
            }
        }
        reply
    })
    .await
    .map_err(|e| format!("task join: {e}"))
}

#[tauri::command]
async fn steam_trending(refresh: bool) -> Result<Value, String> {
    ensure_not_in_game()?;
    tauri::async_runtime::spawn_blocking(move || {
        sync_in_game_and_clips_dir_from_status();
        ensure_not_in_game()?;
        steam::load_trending(refresh).map(|r| serde_json::to_value(r).unwrap())
    })
    .await
    .map_err(|e| format!("task join: {e}"))?
}

#[tauri::command]
async fn steam_recommendations(category: String, based_on: String, refresh: bool) -> Result<Value, String> {
    ensure_not_in_game()?;
    tauri::async_runtime::spawn_blocking(move || {
        sync_in_game_and_clips_dir_from_status();
        ensure_not_in_game()?;
        steam::load_recommendations(&category, &based_on, refresh).map(|r| serde_json::to_value(r).unwrap())
    })
    .await
    .map_err(|e| format!("task join: {e}"))?
}

#[tauri::command]
async fn steam_game_details(app_id: u32) -> Result<Value, String> {
    ensure_not_in_game()?;
    tauri::async_runtime::spawn_blocking(move || {
        sync_in_game_and_clips_dir_from_status();
        ensure_not_in_game()?;
        steam::fetch_game_details(app_id).map(|r| serde_json::to_value(r).unwrap())
    })
    .await
    .map_err(|e| format!("task join: {e}"))?
}

fn clips_dir_cached() -> PathBuf {
    {
        let guard = clips_dir_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((exp, dir)) = guard.as_ref() {
            if *exp > Instant::now() {
                return dir.clone();
            }
        }
    }
    let dir = {
        let reply = call_daemon_sync(&json!({ "cmd": "status" }));
        reply
            .get("data")
            .and_then(|d| d.get("clips_dir"))
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Config::load()
                    .map(|c| c.resolved_clips_dir())
                    .unwrap_or_else(|_| config::default_clips_dir())
            })
    };
    *clips_dir_cache().lock().unwrap_or_else(|e| e.into_inner()) =
        Some((Instant::now() + CLIPS_DIR_CACHE_TTL, dir.clone()));
    dir
}

/// Parse an HTTP `Range: bytes=...` header safely with overflow protection and a hard chunk cap.
pub(crate) fn parse_range(hdr: &str, total: u64, max_chunk: u64) -> Result<(u64, u64), StatusCode> {
    if total == 0 {
        return Err(StatusCode::RANGE_NOT_SATISFIABLE);
    }
    let spec = hdr.strip_prefix("bytes=").ok_or(StatusCode::BAD_REQUEST)?;
    if spec.contains(',') {
        return Err(StatusCode::RANGE_NOT_SATISFIABLE);
    }
    let (a, b) = spec.split_once('-').ok_or(StatusCode::BAD_REQUEST)?;
    if a.is_empty() && b.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (start, req_end) = if a.is_empty() {
        let suffix: u64 = b.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
        if suffix == 0 {
            return Err(StatusCode::RANGE_NOT_SATISFIABLE);
        }
        (total.saturating_sub(suffix), total - 1)
    } else {
        let s: u64 = a.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
        if s >= total {
            return Err(StatusCode::RANGE_NOT_SATISFIABLE);
        }
        let e = if b.is_empty() {
            total - 1
        } else {
            let parsed_end: u64 = b.parse().map_err(|_| StatusCode::BAD_REQUEST)?;
            parsed_end.min(total - 1)
        };
        if s > e {
            return Err(StatusCode::RANGE_NOT_SATISFIABLE);
        }
        (s, e)
    };
    let capped_end = req_end.min(start.saturating_add(max_chunk.saturating_sub(1)));
    Ok((start, capped_end))
}

fn empty_response(status: StatusCode) -> HttpResponse<Vec<u8>> {
    HttpResponse::builder().status(status).body(Vec::new()).unwrap()
}

pub(crate) fn serve_media_from_dir(dir: &Path, req: &HttpRequest<Vec<u8>>) -> HttpResponse<Vec<u8>> {
    let uri = req.uri().path();
    let Some((kind, id)) = uri.trim_start_matches('/').split_once('/') else {
        return empty_response(StatusCode::BAD_REQUEST);
    };
    if clips::validate_clip_id(id).is_err() {
        return empty_response(StatusCode::BAD_REQUEST);
    }

    let candidates: Vec<(PathBuf, &str)> = match kind {
        "thumb" => vec![(dir.join(format!("{id}.jpg")), "image/jpeg")],
        "media" => vec![
            (dir.join(format!("{id}.mp4")), "video/mp4"),
            (dir.join(format!("{id}.mkv")), "video/x-matroska"),
            (dir.join(format!("{id}.webm")), "video/webm"),
        ],
        _ => return empty_response(StatusCode::NOT_FOUND),
    };

    // Open atomically with O_NOFOLLOW | O_NONBLOCK (zero TOCTOU symlink race, never blocks on FIFO).
    let mut opened = None;
    for (p, mime) in candidates {
        if let Ok(f) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&p)
        {
            if f.metadata().map(|m| m.is_file()).unwrap_or(false) {
                opened = Some((f, mime));
                break;
            }
        }
    }
    let Some((mut f, mime)) = opened else {
        return empty_response(StatusCode::NOT_FOUND);
    };
    let Ok(md) = f.metadata() else {
        return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let total = md.len();
    if total == 0 {
        return HttpResponse::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, "0")
            .body(Vec::new())
            .unwrap();
    }

    if let Some(range_hdr) = req.headers().get(header::RANGE).and_then(|v| v.to_str().ok()) {
        let (start, end) = match parse_range(range_hdr, total, MAX_MEDIA_CHUNK) {
            Ok(r) => r,
            Err(StatusCode::RANGE_NOT_SATISFIABLE) => {
                return HttpResponse::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{total}"))
                    .body(Vec::new())
                    .unwrap();
            }
            Err(code) => return empty_response(code),
        };
        let len = (end - start + 1) as usize;
        let mut buf = vec![0u8; len];
        if f.seek(SeekFrom::Start(start)).is_err() || f.read_exact(&mut buf).is_err() {
            return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
        }
        return HttpResponse::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}"))
            .header(header::CONTENT_LENGTH, len.to_string())
            .body(buf)
            .unwrap();
    }

    // Non-Range request: serve full small file (<= MAX_MEDIA_CHUNK) or first capped 206 chunk.
    if total <= MAX_MEDIA_CHUNK {
        let mut buf = vec![0u8; total as usize];
        if f.read_exact(&mut buf).is_err() {
            return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
        }
        HttpResponse::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, total.to_string())
            .body(buf)
            .unwrap()
    } else {
        let end = MAX_MEDIA_CHUNK - 1;
        let mut buf = vec![0u8; MAX_MEDIA_CHUNK as usize];
        if f.read_exact(&mut buf).is_err() {
            return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
        }
        HttpResponse::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_RANGE, format!("bytes 0-{end}/{total}"))
            .header(header::CONTENT_LENGTH, MAX_MEDIA_CHUNK.to_string())
            .body(buf)
            .unwrap()
    }
}

fn shutdown_daemon_if_configured() {
    let should_stop = Config::load().map(|c| c.stop_on_window_close).unwrap_or(true);
    if should_stop {
        let _ = call_daemon_sync(&json!({ "cmd": "shutdown" }));
    }
}

fn main() {
    ensure_daemon_running();
    let app = tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("blazemedia", |_ctx, req, responder| {
            tauri::async_runtime::spawn_blocking(move || {
                let dir = clips_dir_cached();
                let resp = serve_media_from_dir(&dir, &req);
                responder.respond(resp);
            });
        })
        .invoke_handler(tauri::generate_handler![
            daemon_rpc,
            steam_trending,
            steam_recommendations,
            steam_game_details
        ])
        .setup(|app| {
            spawn_event_bridge(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Blaze Motion desktop application");

    app.run(|_handle, event| {
        if let tauri::RunEvent::Exit = event {
            shutdown_daemon_if_configured();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn range_parsing_caps_and_prevents_overflow() {
        assert_eq!(parse_range("bytes=0-9", 100, 50), Ok((0, 9)));
        assert_eq!(parse_range("bytes=0-", 100, 16), Ok((0, 15)));
        assert_eq!(parse_range("bytes=-10", 100, 50), Ok((90, 99)));
        assert_eq!(parse_range("bytes=-80", 100, 16), Ok((20, 35)));
        assert_eq!(parse_range("bytes=18446744073709551610-", 100, 16), Err(StatusCode::RANGE_NOT_SATISFIABLE));
        assert_eq!(parse_range("bytes=50-10", 100, 16), Err(StatusCode::RANGE_NOT_SATISFIABLE));
        assert_eq!(parse_range("bytes=-", 100, 16), Err(StatusCode::BAD_REQUEST));
        assert_eq!(parse_range("bytes=abc-def", 100, 16), Err(StatusCode::BAD_REQUEST));
    }

    #[test]
    fn media_protocol_blocks_traversal_and_symlinks() {
        let dir = std::env::temp_dir().join(format!("bm-ui-media-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let secret = dir.join("secret.txt");
        fs::write(&secret, b"TOPSECRET").unwrap();
        symlink(&secret, dir.join("sym_clip.mp4")).unwrap();
        fs::write(dir.join("real_clip.mp4"), b"0123456789ABCDEF").unwrap();

        // Path traversal -> 400
        let req_bad = HttpRequest::builder().uri("blazemedia://localhost/media/..%2Fsecret").body(Vec::new()).unwrap();
        assert_eq!(serve_media_from_dir(&dir, &req_bad).status(), StatusCode::BAD_REQUEST);

        // Symlink -> 404 (O_NOFOLLOW)
        let req_sym = HttpRequest::builder().uri("blazemedia://localhost/media/sym_clip").body(Vec::new()).unwrap();
        assert_eq!(serve_media_from_dir(&dir, &req_sym).status(), StatusCode::NOT_FOUND);

        // Real file with Range -> 206 Partial Content
        let req_ok = HttpRequest::builder()
            .uri("blazemedia://localhost/media/real_clip")
            .header(header::RANGE, "bytes=4-7")
            .body(Vec::new())
            .unwrap();
        let resp = serve_media_from_dir(&dir, &req_ok);
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(resp.body(), b"4567");

        let _ = fs::remove_dir_all(&dir);
    }
}
