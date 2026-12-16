//! Niri IPC event-stream client. Blocking read on a socket: zero CPU while
//! idle, no polling.

use blaze_core::detect::WindowInfo;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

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

/// Runs forever, reconnecting if Niri restarts. `on_event` gets parsed events;
/// `on_disconnect` lets the caller drop stale window state.
pub fn run(mut on_event: impl FnMut(NiriEvent), mut on_disconnect: impl FnMut()) {
    let mut warned = false;
    loop {
        match std::env::var("NIRI_SOCKET") {
            Ok(path) => match connect(&path) {
                Ok(reader) => {
                    warned = false;
                    eprintln!("niri: event stream connected");
                    for line in reader.lines() {
                        let Ok(line) = line else { break };
                        if let Some(ev) = parse_event(&line) {
                            on_event(ev);
                        }
                    }
                    eprintln!("niri: event stream closed");
                    on_disconnect();
                }
                Err(e) => {
                    if !warned {
                        eprintln!("niri: connect failed: {e}");
                        warned = true;
                    }
                }
            },
            Err(_) => {
                if !warned {
                    eprintln!("niri: NIRI_SOCKET not set; game detection disabled until it appears");
                    warned = true;
                }
            }
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

fn connect(path: &str) -> std::io::Result<BufReader<UnixStream>> {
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
