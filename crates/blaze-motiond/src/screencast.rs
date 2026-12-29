//! Niri's `org.gnome.Mutter.ScreenCast` session (no consent dialog on Niri).
//! Pure Rust over D-Bus; the PipeWire node id is handed to `blaze-capture`.
//! The session lives as long as this struct (and its D-Bus connection) does.

use std::collections::HashMap;
use std::sync::mpsc::channel;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, Value};

const NS: &str = "org.gnome.Mutter.ScreenCast";

pub struct ScreenCast {
    _conn: Connection,
    session: Proxy<'static>,
    pub node_id: u32,
}

impl ScreenCast {
    pub fn start(connector: &str, show_cursor: bool) -> Result<ScreenCast, String> {
        let e = |c: &str, err: zbus::Error| format!("screencast {c}: {err}");
        let conn = Connection::session().map_err(|x| e("connect", x))?;
        let sc = Proxy::new(&conn, NS, "/org/gnome/Mutter/ScreenCast", NS).map_err(|x| e("proxy", x))?;
        let opts: HashMap<&str, Value> = HashMap::new();
        let sess_path: OwnedObjectPath = sc.call("CreateSession", &(opts,)).map_err(|x| e("CreateSession", x))?;
        let session = Proxy::new(&conn, NS, sess_path.clone(), format!("{NS}.Session")).map_err(|x| e("session proxy", x))?;
        let mut props: HashMap<&str, Value> = HashMap::new();
        props.insert("cursor-mode", Value::U32(if show_cursor { 1 } else { 0 })); // 1=embedded, 0=hidden
        let stream_path: OwnedObjectPath =
            session.call("RecordMonitor", &(connector, props)).map_err(|x| e("RecordMonitor", x))?;
        let stream = Proxy::new(&conn, NS, stream_path, format!("{NS}.Stream")).map_err(|x| e("stream proxy", x))?;

        // Subscribe before Start so the signal cannot be missed.
        let mut signals = stream.receive_signal("PipeWireStreamAdded").map_err(|x| e("subscribe", x))?;
        let (tx, rx) = channel::<u32>();
        std::thread::spawn(move || {
            if let Some(msg) = signals.next() {
                if let Ok(node) = msg.body().deserialize::<u32>() {
                    let _ = tx.send(node);
                }
            }
        });
        session.call_method("Start", &()).map_err(|x| e("Start", x))?;
        let node_id = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "screencast: no PipeWire stream announced within 5s".to_string())?;
        Ok(ScreenCast { _conn: conn, session, node_id })
    }

    pub fn stop(&self) {
        let _ = self.session.call_method("Stop", &());
    }
}

impl Drop for ScreenCast {
    fn drop(&mut self) {
        self.stop();
    }
}
