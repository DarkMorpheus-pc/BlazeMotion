//! Thin client for blaze-motiond. Used by Niri keybinds and scripts.
//!
//! Exit codes: 0 ok, 1 daemon returned an error, 3 daemon not running.
//! When Blaze Motion is closed the bind is a silent no-op (exit 3).

use blaze_core::config::{self, Config};
use blaze_core::protocol::{Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: blazectl <command>\n  save-clip [--long]\n  bookmark\n  buffer on|off   (buffer_mode = on-demand)\n  status\n  ack-sync\n  events          stream game/clip events (JSON lines)\n  install-binds   write ~/.config/niri/blaze-motion.kdl\n  print-binds\n  gpus [--force]  show GPUs, working encoders and the automatic choice"
    );
    ExitCode::from(64)
}

fn connect() -> Result<UnixStream, ExitCode> {
    UnixStream::connect(config::socket_path()).map_err(|_| ExitCode::from(3))
}

fn call(req: &Request) -> Result<(Response, BufReader<UnixStream>), ExitCode> {
    let mut s = connect()?;
    let line = serde_json::to_string(req).unwrap();
    if writeln!(s, "{line}").is_err() {
        return Err(ExitCode::from(3));
    }
    let mut r = BufReader::new(s);
    let mut buf = String::new();
    if r.read_line(&mut buf).unwrap_or(0) == 0 {
        return Err(ExitCode::from(3));
    }
    let resp: Response = serde_json::from_str(&buf).map_err(|e| {
        eprintln!("bad daemon reply: {e}");
        ExitCode::from(1)
    })?;
    Ok((resp, r))
}

fn simple(req: Request) -> ExitCode {
    match call(&req) {
        Ok((Response::Ok { data }, _)) => {
            if let Some(d) = data {
                println!("{}", serde_json::to_string_pretty(&d).unwrap());
            }
            ExitCode::SUCCESS
        }
        Ok((Response::Error { message }, _)) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
        Err(c) => c,
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["save-clip"] => simple(Request::SaveClip { long: false }),
        ["save-clip", "--long"] => simple(Request::SaveClip { long: true }),
        ["bookmark"] => simple(Request::Bookmark),
        ["buffer", "on"] => simple(Request::Buffer { on: true }),
        ["buffer", "off"] => simple(Request::Buffer { on: false }),
        ["status"] => simple(Request::Status),
        ["ack-sync"] => simple(Request::AckSync),
        ["events"] => match call(&Request::Subscribe) {
            Ok((Response::Ok { .. }, r)) => {
                for l in r.lines().map_while(Result::ok) {
                    println!("{l}");
                }
                ExitCode::SUCCESS
            }
            Ok((Response::Error { message }, _)) => {
                eprintln!("error: {message}");
                ExitCode::from(1)
            }
            Err(c) => c,
        },
        ["gpus"] | ["gpus", "--force"] => gpus(args.len() == 2),
        ["print-binds"] | ["install-binds"] => {
            let cfg = match Config::load() {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("config error: {e}");
                    return ExitCode::from(2);
                }
            };
            let kdl = match config::niri_binds_kdl(&cfg) {
                Ok(k) => k,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            };
            if args[0] == "print-binds" {
                print!("{kdl}");
                return ExitCode::SUCCESS;
            }
            let dir = std::env::var_os("XDG_CONFIG_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
                .unwrap_or_default()
                .join("niri");
            let path = dir.join("blaze-motion.kdl");
            if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, kdl)) {
                eprintln!("{}: {e}", path.display());
                return ExitCode::from(1);
            }
            println!("wrote {}\nadd this line to your niri config.kdl (once):\n  include \"blaze-motion.kdl\"", path.display());
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}

fn gpus(force: bool) -> ExitCode {
    use blaze_core::gpu::{self, SystemRunner};
    let cfg = match Config::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            return ExitCode::from(2);
        }
    };
    let root = gpu::sysfs_root();
    let ctx = gpu::context(&root);
    let cands = gpu::probe_all(&SystemRunner, gpu::enumerate(&root), &ctx, force);
    let sel = gpu::select(&cands, &ctx, &cfg.gpu);
    let out = serde_json::json!({ "context": ctx, "gpus": cands, "selection": sel });
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    ExitCode::SUCCESS
}
