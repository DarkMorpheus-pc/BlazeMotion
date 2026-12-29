//! Thin client for blaze-motiond. Used by Niri keybinds and scripts.
//!
//! Exit codes: 0 ok, 1 daemon returned an error, 3 daemon not running
//! (hotkey/action commands exit 3 silently when Blaze Motion is closed;
//! `blazectl status` prints structured JSON and exits 0 unless `--exit-code` is passed).

use blaze_core::config::{self, Config};
use blaze_core::export::ExportPresetId;
use blaze_core::protocol::{Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: blazectl <command>\n\
         \x20 save-clip [--long]\n\
         \x20 bookmark\n\
         \x20 test-sound                 play clip-saved audio cue\n\
         \x20 shutdown                   stop capture and exit daemon\n\
         \x20 buffer on|off              (buffer_mode = on-demand)\n\
         \x20 status [--json] [--exit-code]\n\
         \x20 ack-sync\n\
         \x20 events                     stream game/clip events (JSON lines)\n\
         \x20 clips                      list saved clips and folders\n\
         \x20 delete-clip <id>\n\
         \x20 create-folder <name>\n\
         \x20 config [--toml]            show active daemon config\n\
         \x20 audio-nodes                list live PipeWire audio nodes\n\
         \x20 displays                   list connected DRM monitors\n\
         \x20 export <id> <preset>       discord-10 | discord-25 | shorts-vertical | lossless-mkv\n\
         \x20 install-binds              write SolarUI & Niri blaze-motion.kdl\n\
         \x20 print-binds\n\
         \x20 gpus [--force]             show GPUs, working encoders and the automatic choice"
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

fn stopped_status_json(socket: &str, stop_on_window_close: bool) -> serde_json::Value {
    serde_json::json!({
        "running": false,
        "state": "stopped",
        "socket": socket,
        "stop_on_window_close": stop_on_window_close,
    })
}

fn parse_status_args(args: &[&str]) -> Option<bool> {
    if args.first().copied() != Some("status") {
        return None;
    }
    let mut strict_exit = false;
    for &flag in &args[1..] {
        match flag {
            "--json" => {}
            "--exit-code" => strict_exit = true,
            _ => return None,
        }
    }
    Some(strict_exit)
}

fn format_status_result(
    reply: Result<(Response, Option<BufReader<UnixStream>>), ExitCode>,
    sock: &str,
    stop_on_window_close: bool,
    strict_exit: bool,
) -> (ExitCode, Option<String>) {
    match reply {
        Ok((Response::Ok { data }, _)) => (
            ExitCode::SUCCESS,
            data.map(|d| serde_json::to_string_pretty(&d).unwrap()),
        ),
        Ok((Response::Error { message }, _)) => {
            eprintln!("error: {message}");
            (ExitCode::from(1), None)
        }
        Err(code) if code == ExitCode::from(3) => {
            let body = serde_json::to_string_pretty(&stopped_status_json(sock, stop_on_window_close))
                .unwrap();
            let exit = if strict_exit { code } else { ExitCode::SUCCESS };
            (exit, Some(body))
        }
        Err(code) => (code, None),
    }
}

fn status_cmd(strict_exit: bool) -> ExitCode {
    let stop_on_window_close = Config::load()
        .map(|c| c.stop_on_window_close)
        .unwrap_or(true);
    let sock = config::socket_path().display().to_string();
    let reply = call(&Request::Status).map(|(r, reader)| (r, Some(reader)));
    let (exit, out) = format_status_result(reply, &sock, stop_on_window_close, strict_exit);
    if let Some(text) = out {
        println!("{text}");
    }
    exit
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["save-clip"] => simple(Request::SaveClip { long: false }),
        ["save-clip", "--long"] => simple(Request::SaveClip { long: true }),
        ["bookmark"] => simple(Request::Bookmark),
        ["test-sound"] => simple(Request::TestSound),
        ["shutdown"] => simple(Request::Shutdown),
        ["buffer", "on"] => simple(Request::Buffer { on: true }),
        ["buffer", "off"] => simple(Request::Buffer { on: false }),
        args_slice if matches!(args_slice.first().copied(), Some("status")) => {
            match parse_status_args(args_slice) {
                Some(strict_exit) => status_cmd(strict_exit),
                None => usage(),
            }
        }
        ["ack-sync"] => simple(Request::AckSync),
        ["clips"] => simple(Request::ListClips),
        ["delete-clip", id] => simple(Request::DeleteClip { id: (*id).into() }),
        ["create-folder", name] => simple(Request::CreateFolder { name: (*name).into() }),
        ["config"] => simple(Request::GetConfig),
        ["config", "--toml"] => simple(Request::GetConfigToml),
        ["audio-nodes"] => simple(Request::ListAudioNodes),
        ["displays"] => simple(Request::ListDisplays),
        ["export", id, preset] => {
            let parsed: Result<ExportPresetId, _> = serde_json::from_str(&format!("\"{preset}\""));
            match parsed {
                Ok(p) => simple(Request::ExportClip { id: (*id).into(), preset: p }),
                Err(_) => {
                    eprintln!("unknown preset '{preset}' (use discord-10, discord-25, shorts-vertical, lossless-mkv)");
                    ExitCode::from(64)
                }
            }
        }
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
            if args[0] == "print-binds" {
                match config::niri_binds_kdl(&cfg) {
                    Ok(k) => {
                        print!("{k}");
                        return ExitCode::SUCCESS;
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        return ExitCode::from(2);
                    }
                }
            }
            match config::install_niri_binds(&cfg) {
                Ok(path) => {
                    println!(
                        "wrote {}\nensure your Niri config includes:\n  include optional=true \"blaze-motion.kdl\"",
                        path.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(1)
                }
            }
        }
        _ => usage(),
    }
}

fn gpus(force: bool) -> ExitCode {
    // Prefer daemon's cached report when it is running (unless --force).
    if !force {
        if let Ok((Response::Ok { data: Some(d) }, _)) = call(&Request::GetGpus { refresh: false }) {
            println!("{}", serde_json::to_string_pretty(&d).unwrap());
            return ExitCode::SUCCESS;
        }
    }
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

#[cfg(test)]
mod tests {
    use super::{format_status_result, parse_status_args, stopped_status_json};
    use std::process::ExitCode;

    #[test]
    fn stopped_status_json_has_expected_fields() {
        let v = stopped_status_json("/run/user/1000/blaze-motion.sock", true);
        assert_eq!(v["running"], false);
        assert_eq!(v["state"], "stopped");
        assert_eq!(v["socket"], "/run/user/1000/blaze-motion.sock");
        assert_eq!(v["stop_on_window_close"], true);
    }

    #[test]
    fn parse_status_args_accepts_json_and_exit_code_in_any_order() {
        assert_eq!(parse_status_args(&["status"]), Some(false));
        assert_eq!(parse_status_args(&["status", "--json"]), Some(false));
        assert_eq!(parse_status_args(&["status", "--exit-code"]), Some(true));
        assert_eq!(
            parse_status_args(&["status", "--json", "--exit-code"]),
            Some(true)
        );
        assert_eq!(
            parse_status_args(&["status", "--exit-code", "--json"]),
            Some(true)
        );
        assert_eq!(parse_status_args(&["status", "--bogus"]), None);
    }

    #[test]
    fn stopped_status_exit_codes_match_strict_flag() {
        let (exit_default, out_default) = format_status_result(
            Err(ExitCode::from(3)),
            "/run/user/1000/blaze-motion.sock",
            true,
            false,
        );
        assert_eq!(exit_default, ExitCode::SUCCESS);
        let parsed: serde_json::Value = serde_json::from_str(out_default.as_deref().unwrap()).unwrap();
        assert_eq!(parsed["running"], false);
        assert_eq!(parsed["state"], "stopped");

        let (exit_strict, out_strict) = format_status_result(
            Err(ExitCode::from(3)),
            "/run/user/1000/blaze-motion.sock",
            false,
            true,
        );
        assert_eq!(exit_strict, ExitCode::from(3));
        let parsed_strict: serde_json::Value =
            serde_json::from_str(out_strict.as_deref().unwrap()).unwrap();
        assert_eq!(parsed_strict["stop_on_window_close"], false);
    }
}
