mod capture;
mod niri;
mod screencast;

use blaze_core::config::{self, Config};
use blaze_core::detect::{self, GameInfo, LinuxProc, WindowInfo};
use blaze_core::protocol::{Request, Response, Status};
use blaze_core::session::{Event, PendingSync, Session};
use capture::Recorder;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

struct Shared {
    on_demand: bool,
    cfg: Config,
    session: Session,
    subs: Vec<Sender<String>>,
    rec: Recorder,
    /// window id -> (app_id, had_title) of the last detection, to skip rework
    seen: HashMap<u64, (Option<String>, bool)>,
}

type State = Arc<Mutex<Shared>>;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn state_file() -> std::path::PathBuf {
    config::state_dir().join("state.json")
}

fn load_pending() -> Option<PendingSync> {
    serde_json::from_slice::<Option<PendingSync>>(&std::fs::read(state_file()).ok()?).ok().flatten()
}

fn persist_pending(p: &Option<PendingSync>) {
    let path = state_file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(bytes) = serde_json::to_vec(p) {
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn broadcast(sh: &mut Shared, events: &[Event]) {
    for ev in events {
        let Ok(mut line) = serde_json::to_string(ev) else { continue };
        line.push('\n');
        sh.subs.retain(|s| s.send(line.clone()).is_ok());
    }
}

fn handle_window(state: &State, w: WindowInfo) {
    let mut sh = state.lock().unwrap();
    let sig = (w.app_id.clone(), w.title.as_deref().is_some_and(|t| !t.is_empty()));
    if sh.seen.get(&w.id) == Some(&sig) {
        return; // title churn on an already classified window
    }
    sh.seen.insert(w.id, sig);
    let detected = detect::detect(&w, &sh.cfg.games, &LinuxProc);
    let evs = sh.session.window_update(w.id, detected, now());
    finish(&mut sh, state, evs);
}

fn apply_policy(sh: &mut Shared, state: &State) {
    let wanted = blaze_core::buffer::buffer_wanted(sh.cfg.buffer_mode, sh.session.in_game(), sh.on_demand);
    let st = state.clone();
    let cfg = sh.cfg.clone();
    sh.rec.want(wanted, &cfg, move |gen, ok| on_helper_exit(&st, gen, ok));
}

fn on_helper_exit(state: &State, gen: u64, ok: bool) {
    let delay = state.lock().unwrap().rec.handle_exit(gen, ok);
    if let Some(d) = delay {
        let st = state.clone();
        std::thread::spawn(move || {
            std::thread::sleep(d);
            let mut sh = st.lock().unwrap();
            apply_policy(&mut sh, &st);
        });
    }
}

fn finish(sh: &mut Shared, state: &State, evs: Vec<Event>) {
    if evs.is_empty() {
        return;
    }
    for e in &evs {
        match e {
            Event::GameStarted { game, category } => {
                eprintln!("game started: {} [{}]", game.name, category.id())
            }
            Event::GameExited { game, category, played_secs } => eprintln!(
                "game exited: {} [{}] after {played_secs}s -> trends sync queued",
                game.name,
                category.id()
            ),
            _ => {}
        }
    }
    persist_pending(&sh.session.pending_sync);
    broadcast(sh, &evs);
    apply_policy(sh, state);
}

fn status(sh: &Shared) -> Status {
    let cur: Option<GameInfo> = sh.session.current_game().cloned();
    let cat = cur.as_ref().map(|g| blaze_core::category::infer(&g.name, &[]));
    Status {
        version: env!("CARGO_PKG_VERSION").into(),
        in_game: sh.session.in_game(),
        current_game: cur,
        current_category: cat,
        pending_sync: sh.session.pending_sync.clone(),
        capture_backend: sh.rec.state_name(),
        buffer_mode: sh.cfg.buffer_mode,
        buffer_wanted: blaze_core::buffer::buffer_wanted(sh.cfg.buffer_mode, sh.session.in_game(), sh.on_demand),
    }
}

fn save_clip(state: &State, long: bool) -> Response {
    // Plan under the lock, do the slow I/O without it.
    let plan = {
        let mut sh = state.lock().unwrap();
        let game = sh.session.current_game().map(|g| g.name.clone());
        let cfg = sh.cfg.clone();
        sh.rec.plan_save(&cfg, long, game.as_deref())
    };
    let plan = match plan {
        Ok(p) => p,
        Err(e) => return Response::err(e),
    };
    match capture::execute_save(plan) {
        Ok(c) => {
            let mut sh = state.lock().unwrap();
            eprintln!("clip saved: {} ({}s)", c.path, c.duration_secs);
            broadcast(&mut sh, &[Event::ClipSaved { path: c.path.clone(), duration_secs: c.duration_secs }]);
            Response::data(serde_json::json!({ "path": c.path, "duration_secs": c.duration_secs }))
        }
        Err(e) => Response::err(e),
    }
}

fn handle_request(state: &State, req: Request) -> Response {
    if let Request::SaveClip { long } = req {
        return save_clip(state, long);
    }
    let mut sh = state.lock().unwrap();
    match req {
        Request::Ping => Response::ok(),
        Request::Status => Response::data(serde_json::to_value(status(&sh)).unwrap()),
        Request::SaveClip { .. } => unreachable!("handled above"),
        Request::Bookmark => match sh.rec.add_bookmark() {
            Ok(()) => Response::ok(),
            Err(e) => Response::err(e),
        },
        Request::Buffer { on } => {
            if sh.cfg.buffer_mode != blaze_core::buffer::BufferMode::OnDemand {
                return Response::err("buffer on/off only applies when buffer_mode = \"on-demand\"");
            }
            sh.on_demand = on;
            eprintln!("buffer {}", if on { "on" } else { "off" });
            apply_policy(&mut sh, state);
            Response::ok()
        }
        Request::AckSync => {
            if sh.session.ack_sync() {
                persist_pending(&None);
                Response::ok()
            } else {
                Response::err("a game is running; trends sync is deferred until it exits")
            }
        }
        Request::Subscribe => Response::err("subscribe handled by connection loop"),
    }
}

fn serve(state: State, stream: UnixStream) {
    let Ok(read_half) = stream.try_clone() else { return };
    let mut out = stream;
    for line in BufReader::new(read_half).lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(out, "{}", serde_json::to_string(&Response::err(format!("bad request: {e}"))).unwrap());
                continue;
            }
        };
        if req == Request::Subscribe {
            let (tx, rx) = channel::<String>();
            state.lock().unwrap().subs.push(tx);
            let _ = writeln!(out, "{}", serde_json::to_string(&Response::ok()).unwrap());
            for msg in rx {
                if out.write_all(msg.as_bytes()).is_err() {
                    return;
                }
            }
            return;
        }
        let resp = handle_request(&state, req);
        if writeln!(out, "{}", serde_json::to_string(&resp).unwrap()).is_err() {
            return;
        }
    }
}

fn bind_socket() -> Result<UnixListener, String> {
    let path = config::socket_path();
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Err(format!("another blaze-motiond is already running ({})", path.display()));
        }
        let _ = std::fs::remove_file(&path);
    }
    let l = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Ok(l)
}

fn main() {
    // Dev aid: `blaze-motiond --probe-screencast <connector>` starts and stops a session.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--probe-screencast") {
        let conn = args.get(2).map(String::as_str).unwrap_or("eDP-1");
        match screencast::ScreenCast::start(conn) {
            Ok(sc) => {
                println!("screencast ok: connector={conn} pipewire_node={}", sc.node_id);
                use std::io::Write;
                let _ = std::io::stdout().flush();
                let hold: u64 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(0);
                std::thread::sleep(std::time::Duration::from_millis(500 + hold * 1000));
                return;
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            std::process::exit(2);
        }
    };
    let listener = match bind_socket() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };

    let mut session = Session::default();
    session.pending_sync = load_pending();

    let cfg_for_rec = cfg.clone();
    let state: State = Arc::new(Mutex::new(Shared {
        on_demand: false,
        cfg,
        session,
        subs: Vec::new(),
        rec: Recorder::new(&cfg_for_rec),
        seen: HashMap::new(),
    }));
    {
        // Probe GPUs / start the buffer before accepting clients (never mid-game).
        let mut sh = state.lock().unwrap();
        let cfg = sh.cfg.clone();
        sh.rec.probe(&cfg);
        apply_policy(&mut sh, &state);
    }
    eprintln!("blaze-motiond {} listening on {}", env!("CARGO_PKG_VERSION"), config::socket_path().display());

    let niri_state = state.clone();
    let disc_state = state.clone();
    std::thread::Builder::new()
        .name("niri".into())
        .spawn(move || {
            niri::run(
                |ev| match ev {
                    niri::NiriEvent::Windows(list) => {
                        for w in list {
                            handle_window(&niri_state, w);
                        }
                    }
                    niri::NiriEvent::Changed(w) => handle_window(&niri_state, w),
                    niri::NiriEvent::Closed(id) => {
                        let mut sh = niri_state.lock().unwrap();
                        sh.seen.remove(&id);
                        let evs = sh.session.window_closed(id, now());
                        finish(&mut sh, &niri_state, evs);
                    }
                },
                || {
                    // Compositor gone: end any running session cleanly.
                    let mut sh = disc_state.lock().unwrap();
                    let ids: Vec<u64> = sh.seen.keys().copied().collect();
                    sh.seen.clear();
                    for id in ids {
                        let evs = sh.session.window_closed(id, now());
                        finish(&mut sh, &niri_state, evs);
                    }
                },
            )
        })
        .expect("spawn niri thread");

    for conn in listener.incoming() {
        match conn {
            Ok(s) => {
                let st = state.clone();
                let _ = std::thread::Builder::new().name("client".into()).spawn(move || serve(st, s));
            }
            Err(e) => eprintln!("accept: {e}"),
        }
    }
}
