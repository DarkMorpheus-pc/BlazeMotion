//! Niri IPC event-stream client. Blocking read on a socket: zero CPU while
//! idle, no polling.

use blaze_core::detect::WindowInfo;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub enum NiriEvent {
    /// Full snapshot (sent once at connect).
    Windows(Vec<WindowInfo>),
    Changed(WindowInfo),
    Closed(u64),
}

pub fn parse_window(v: &Value) -> Option<WindowInfo> {
    Some(WindowInfo {
        id: v.get("id")?.as_u64()?,
        app_id: v.get("app_id").and_then(Value::as_str).map(str::to_owned),
        title: v.get("title").and_then(Value::as_str).map(str::to_owned),
        pid: v.get("pid").and_then(Value::as_u64).map(|p| p as u32),
    })
}

pub fn parse_event(line: &str) -> Option<NiriEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    if let Some(w) = v.get("WindowsChanged") {
        let list = w.get("windows")?.as_array()?;
        return Some(NiriEvent::Windows(list.iter().filter_map(parse_window).collect()));
    }
    if let Some(w) = v.get("WindowOpenedOrChanged") {
        return parse_window(w.get("window")?).map(NiriEvent::Changed);
    }
    if let Some(w) = v.get("WindowClosed") {
        return Some(NiriEvent::Closed(w.get("id")?.as_u64()?));
    }
    None
}

/// Discover candidate Niri IPC socket paths: first the explicit `NIRI_SOCKET` env var (if set),
/// followed by owned, non-symlink `niri.*.sock` Unix sockets in `runtime_dir` sorted newest-first.
/// This allows `blaze-motiond` to connect even when started before Niri imports `NIRI_SOCKET`
/// into systemd's user manager, and to reconnect automatically after Freeze-Guard restarts Niri.
pub fn discover_niri_sockets_in(env_socket: Option<&str>, runtime_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(raw) = env_socket.map(str::trim).filter(|s| !s.is_empty()) {
        out.push(PathBuf::from(raw));
    }
    let Some(dir) = runtime_dir else { return out };
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else { return out };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return out;
    }
    let owner_uid = dir_meta.uid();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else { continue };
        if !(name_str.starts_with("niri.") && name_str.ends_with(".sock")) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || !meta.file_type().is_socket() || meta.uid() != owner_uid {
            continue;
        }
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        found.push((mtime, path));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, path) in found {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

fn candidate_niri_sockets() -> Vec<PathBuf> {
    let env_sock = std::env::var("NIRI_SOCKET").ok();
    let rt_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    discover_niri_sockets_in(env_sock.as_deref(), rt_dir.as_deref())
}

/// Ask the active Niri compositor (if reachable) to reload its configuration file
/// so updated `blaze-motion.kdl` hotkeys take effect immediately without relogin.
pub fn reload_niri_config() {
    use std::io::Write;
    let Some(sock) = candidate_niri_sockets().into_iter().next() else {
        return;
    };
    if let Ok(mut s) = UnixStream::connect(&sock) {
        let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
        let _ = s.write_all(b"{\"Action\":{\"LoadConfigFile\":{}}}\n");
    }
}

/// Runs forever, reconnecting if Niri restarts. `on_event` gets parsed events;
/// `on_disconnect` lets the caller drop stale window state.
pub fn run(mut on_event: impl FnMut(NiriEvent), mut on_disconnect: impl FnMut()) {
    let mut warned = false;
    loop {
        let candidates = candidate_niri_sockets();
        if candidates.is_empty() {
            if !warned {
                eprintln!("niri: no NIRI_SOCKET or $XDG_RUNTIME_DIR/niri.*.sock found yet; waiting");
                warned = true;
            }
            std::thread::sleep(Duration::from_secs(3));
            continue;
        }
        let mut connected = false;
        let mut last_err = None;
        for path in &candidates {
            match connect(path) {
                Ok(reader) => {
                    connected = true;
                    warned = false;
                    eprintln!("niri: event stream connected ({})", path.display());
                    for line in reader.lines() {
                        let Ok(line) = line else { break };
                        if let Some(ev) = parse_event(&line) {
                            on_event(ev);
                        }
                    }
                    eprintln!("niri: event stream closed");
                    on_disconnect();
                    break;
                }
                Err(e) => {
                    last_err = Some((path.clone(), e));
                }
            }
        }
        if !connected && !warned {
            if let Some((p, e)) = last_err {
                eprintln!("niri: connect failed ({}): {e}", p.display());
            }
            warned = true;
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

fn connect(path: &Path) -> std::io::Result<BufReader<UnixStream>> {
    let mut s = UnixStream::connect(path)?;
    s.write_all(b"\"EventStream\"\n")?;
    let mut r = BufReader::new(s);
    let mut reply = String::new();
    r.read_line(&mut reply)?;
    if !reply.contains("Ok") {
        return Err(std::io::Error::other(format!("niri refused event stream: {reply}")));
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_runtime_niri_sockets_newest_first_and_skips_symlinks() {
        use std::os::unix::net::UnixListener;
        let base = std::env::temp_dir().join(format!("blaze-niri-sock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let sock_old = base.join("niri.wayland-1.100.sock");
        let sock_new = base.join("niri.wayland-1.200.sock");
        let regular = base.join("niri.wayland-1.fake.sock");
        let link = base.join("niri.wayland-1.link.sock");
        let _l1 = UnixListener::bind(&sock_old).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let _l2 = UnixListener::bind(&sock_new).unwrap();
        std::fs::write(&regular, b"not a socket").unwrap();
        std::os::unix::fs::symlink(&sock_new, &link).unwrap();

        // Missing env var -> discovers newest real socket first, ignoring regular files and symlinks
        let list = discover_niri_sockets_in(None, Some(&base));
        assert_eq!(list, vec![sock_new.clone(), sock_old.clone()]);

        // Stale env var -> kept first, followed by live discovered sockets for automatic fallback
        let stale = base.join("niri.wayland-1.999.sock");
        let list_with_stale = discover_niri_sockets_in(Some(stale.to_str().unwrap()), Some(&base));
        assert_eq!(list_with_stale, vec![stale, sock_new, sock_old]);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_real_shaped_events() {
        let open = r#"{"WindowOpenedOrChanged":{"window":{"id":7,"title":"CS2","app_id":"steam_app_730","pid":42,"workspace_id":1}}}"#;
        match parse_event(open) {
            Some(NiriEvent::Changed(w)) => {
                assert_eq!(w.id, 7);
                assert_eq!(w.app_id.as_deref(), Some("steam_app_730"));
                assert_eq!(w.pid, Some(42));
            }
            _ => panic!("bad parse"),
        }
        assert!(matches!(parse_event(r#"{"WindowClosed":{"id":7}}"#), Some(NiriEvent::Closed(7))));
        let snap = r#"{"WindowsChanged":{"windows":[{"id":1,"title":null,"app_id":null,"pid":null}]}}"#;
        assert!(matches!(parse_event(snap), Some(NiriEvent::Windows(v)) if v.len() == 1));
        assert!(parse_event(r#"{"WorkspacesChanged":{}}"#).is_none());
        assert!(parse_event("garbage").is_none());
    }
}
