mod capture;
mod niri;
mod screencast;

use blaze_core::audio;
use blaze_core::clips;
use blaze_core::config::{self, Config};
use blaze_core::detect::{self, GameInfo, LinuxProc, WindowInfo};
use blaze_core::export::{self, ExportPresetId};
use blaze_core::protocol::{AudioNodesPayload, LibraryPayload, Request, Response, Status};
use blaze_core::session::{Event, PendingSync, Session};
use capture::Recorder;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_REQ_BYTES: u64 = 64 * 1024;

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

fn lock_state(state: &State) -> MutexGuard<'_, Shared> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn sanitize_log(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(120).collect()
}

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
    let _ = clips::write_private_json(&state_file(), p);
}

fn broadcast(sh: &mut Shared, events: &[Event]) {
    for ev in events {
        let Ok(mut line) = serde_json::to_string(ev) else { continue };
        line.push('\n');
        sh.subs.retain(|s| s.send(line.clone()).is_ok());
    }
}

fn handle_window(state: &State, w: WindowInfo) {
    let mut sh = lock_state(state);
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
    let delay = lock_state(state).rec.handle_exit(gen, ok);
    if let Some(d) = delay {
        let st = state.clone();
        std::thread::spawn(move || {
            std::thread::sleep(d);
            let mut sh = lock_state(&st);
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
                eprintln!("game started: {} [{}]", sanitize_log(&game.name), category.id())
            }
            Event::GameExited { game, category, played_secs } => eprintln!(
                "game exited: {} [{}] after {played_secs}s -> trends sync queued",
                sanitize_log(&game.name),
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
    let (buffer_filled_secs, buffer_bytes) = sh.rec.ring_stats(sh.cfg.replay_buffer_sec);
    Status {
        version: env!("CARGO_PKG_VERSION").into(),
        in_game: sh.session.in_game(),
        current_game: cur,
        current_category: cat,
        pending_sync: sh.session.pending_sync.clone(),
        capture_backend: sh.rec.state_name(),
        buffer_mode: sh.cfg.buffer_mode,
        buffer_wanted: blaze_core::buffer::buffer_wanted(sh.cfg.buffer_mode, sh.session.in_game(), sh.on_demand),
        buffer_filled_secs,
        buffer_bytes,
        pending_bookmarks: sh.rec.pending_bookmarks_count(),
        active_encoder: sh.rec.active_encoder(),
        clips_dir: sh.rec.clips_dir().to_string_lossy().into_owned(),
    }
}

fn save_clip(state: &State, long: bool) -> Response {
    // Plan under the lock, do the slow I/O without it.
    let plan = {
        let mut sh = lock_state(state);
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
            let mut sh = lock_state(state);
            eprintln!("clip saved: {} ({}s)", c.path, c.duration_secs);
            broadcast(
                &mut sh,
                &[Event::ClipSaved {
                    id: c.id.clone(),
                    path: c.path.clone(),
                    duration_secs: c.duration_secs,
                }],
            );
            Response::data(serde_json::json!({
                "id": c.id,
                "path": c.path,
                "duration_secs": c.duration_secs,
            }))
        }
        Err(e) => Response::err(e),
    }
}

fn get_gpus(state: &State, refresh: bool) -> Response {
    let (in_game, cfg, cached) = {
        let sh = lock_state(state);
        (sh.session.in_game(), sh.cfg.clone(), sh.rec.cached_gpu_report(&sh.cfg))
    };
    if refresh {
        if in_game {
            return Response::err("a game is running; GPU probe is deferred until it exits");
        }
        let report = capture::probe_gpu_report(&cfg);
        let mut sh = lock_state(state);
        let cur_cfg = sh.cfg.clone();
        sh.rec.set_gpu_report(report.clone(), &cur_cfg);
        return Response::data(serde_json::to_value(report).unwrap());
    }
    match cached {
        Some(r) => Response::data(serde_json::to_value(r).unwrap()),
        None => {
            if in_game {
                return Response::err("GPU report not cached yet and a game is running");
            }
            let report = capture::probe_gpu_report(&cfg);
            let mut sh = lock_state(state);
            let cur_cfg = sh.cfg.clone();
            sh.rec.set_gpu_report(report.clone(), &cur_cfg);
            Response::data(serde_json::to_value(report).unwrap())
        }
    }
}

fn export_clip(state: &State, id: String, preset: ExportPresetId) -> Response {
    let (in_game, clips_dir, render_node) = {
        let sh = lock_state(state);
        (sh.session.in_game(), sh.rec.clips_dir(), sh.rec.render_node())
    };
    if in_game {
        return Response::err("a game is running; export is deferred until you exit to protect FPS");
    }
    if let Err(e) = clips::validate_clip_id(&id) {
        return Response::err(e);
    }
    let found = clips::list_clips(&clips_dir).into_iter().find(|c| c.id == id);
    let Some(clip) = found else {
        return Response::err(format!("clip '{id}' not found"));
    };
    match export::run_export(&clips_dir, &clip, preset, render_node.as_deref()) {
        Ok(res) => {
            let mut sh = lock_state(state);
            broadcast(
                &mut sh,
                &[Event::ExportFinished {
                    id: res.clip_id.clone(),
                    output_path: res.output_path.clone(),
                    size_bytes: res.size_bytes,
                }],
            );
            Response::data(serde_json::to_value(res).unwrap())
        }
        Err(e) => Response::err(e),
    }
}

fn handle_request(state: &State, req: Request) -> Response {
    // Slow / I/O-heavy requests run off the daemon mutex.
    match req {
        Request::SaveClip { long } => return save_clip(state, long),
        Request::GetGpus { refresh } => return get_gpus(state, refresh),
        Request::ListClips => {
            let dir = lock_state(state).rec.clips_dir();
            let payload = LibraryPayload {
                clips: clips::list_clips(&dir),
                folders: clips::load_folders(),
            };
            return Response::data(serde_json::to_value(payload).unwrap());
        }
        Request::UpdateClip { id, patch } => {
            let dir = lock_state(state).rec.clips_dir();
            return match clips::update_clip(&dir, &id, patch) {
                Ok(updated) => {
                    let mut sh = lock_state(state);
                    broadcast(&mut sh, &[Event::ClipUpdated { id }]);
                    Response::data(serde_json::to_value(updated).unwrap())
                }
                Err(e) => Response::err(e),
            };
        }
        Request::DeleteClip { id } => {
            let dir = lock_state(state).rec.clips_dir();
            return match clips::delete_clip(&dir, &id) {
                Ok(()) => {
                    let mut sh = lock_state(state);
                    broadcast(&mut sh, &[Event::ClipDeleted { id }]);
                    Response::ok()
                }
                Err(e) => Response::err(e),
            };
        }
        Request::ListFolders => {
            return Response::data(serde_json::json!({ "folders": clips::load_folders() }));
        }
        Request::CreateFolder { name } => {
            return match clips::create_folder(&name) {
                Ok(folders) => Response::data(serde_json::json!({ "folders": folders })),
                Err(e) => Response::err(e),
            };
        }
        Request::ListAudioNodes => {
            return match audio::list_nodes() {
                Ok(nodes) => Response::data(serde_json::to_value(AudioNodesPayload { nodes }).unwrap()),
                Err(e) => Response::err(e),
            };
        }
        Request::ExportClip { id, preset } => return export_clip(state, id, preset),
        _ => {}
    }

    let mut sh = lock_state(state);
    match req {
        Request::Ping => Response::ok(),
        Request::Status => Response::data(serde_json::to_value(status(&sh)).unwrap()),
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
        Request::GetConfig => Response::data(serde_json::to_value(&sh.cfg).unwrap()),
        Request::GetConfigToml => match sh.cfg.to_toml() {
            Ok(toml) => Response::data(serde_json::json!({
                "toml": toml,
                "path": config::config_dir().join("config.toml").to_string_lossy(),
            })),
            Err(e) => Response::err(e),
        },
        Request::SetConfig { config: next } => {
            if let Err(e) = next.save() {
                return Response::err(e);
            }
            let old = std::mem::replace(&mut sh.cfg, next.clone());
            if old.hotkeys != sh.cfg.hotkeys {
                let _ = config::install_niri_binds(&sh.cfg);
            }
            let wanted = blaze_core::buffer::buffer_wanted(sh.cfg.buffer_mode, sh.session.in_game(), sh.on_demand);
            let st = state.clone();
            let cfg_copy = sh.cfg.clone();
            sh.rec.apply_config(&old, &cfg_copy, wanted, move |gen, ok| on_helper_exit(&st, gen, ok));
            broadcast(&mut sh, &[Event::ConfigUpdated]);
            Response::data(serde_json::to_value(&sh.cfg).unwrap())
        }
        Request::InstallBinds => match config::install_niri_binds(&sh.cfg) {
            Ok(path) => Response::data(serde_json::json!({ "path": path.to_string_lossy() })),
            Err(e) => Response::err(e),
        },
        Request::Subscribe => Response::err("subscribe handled by connection loop"),
        // handled above
        Request::SaveClip { .. }
        | Request::GetGpus { .. }
        | Request::ListClips
        | Request::UpdateClip { .. }
        | Request::DeleteClip { .. }
        | Request::ListFolders
        | Request::CreateFolder { .. }
        | Request::ListAudioNodes
        | Request::ExportClip { .. } => unreachable!(),
    }
}

fn serve(state: State, stream: UnixStream) {
    let Ok(read_half) = stream.try_clone() else { return };
    let mut out = stream;
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    loop {
        line.clear();
        let Ok(n) = (&mut reader).take(MAX_REQ_BYTES).read_line(&mut line) else { return };
        if n == 0 {
            return;
        }
        if n as u64 >= MAX_REQ_BYTES && !line.ends_with('\n') {
            let _ = writeln!(out, "{}", serde_json::to_string(&Response::err("request too large")).unwrap());
            return;
        }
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
            lock_state(&state).subs.push(tx);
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
    // umask(0o077) was already applied in main(), so bind creates the socket 0600 atomically.
    UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() {
    // Every file/socket we create is private to the current user (0600/0700).
    unsafe { libc::umask(0o077) };

    // Dev aid: `blaze-motiond --probe-screencast <connector>` starts and stops a session.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--probe-screencast") {
        let conn = args.get(2).map(String::as_str).unwrap_or("eDP-1");
        match screencast::ScreenCast::start(conn) {
            Ok(sc) => {
                println!("screencast ok: connector={conn} pipewire_node={}", sc.node_id);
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
        let mut sh = lock_state(&state);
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
                        let mut sh = lock_state(&niri_state);
                        sh.seen.remove(&id);
                        let evs = sh.session.window_closed(id, now());
                        finish(&mut sh, &niri_state, evs);
                    }
                },
                || {
                    // Compositor gone: end any running session cleanly.
                    let mut sh = lock_state(&disc_state);
                    let ids: Vec<u64> = sh.seen.keys().copied().collect();
                    sh.seen.clear();
                    for id in ids {
                        let evs = sh.session.window_closed(id, now());
                        finish(&mut sh, &disc_state, evs);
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
