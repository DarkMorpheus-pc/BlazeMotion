//! blaze-capture: PipeWire DMA-BUF screencast -> GPU encode -> segment ring.

extern crate ffmpeg_sys_next;
mod encoder;

use blaze_core::ring::Ring;
use encoder::{Config, Pipeline};
use pipewire as pw;
use pw::{properties::properties, spa};
use spa::pod::{Object, Pod, Property, PropertyFlags, Value};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const DRM_FORMAT_MOD_LINEAR: i64 = 0;

fn pod_bytes(obj: Object) -> Vec<u8> {
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(obj))
        .expect("serialize pod")
        .0
        .into_inner()
}

/// EnumFormat: BGRx/BGRA/RGBx/RGBA, DMA-BUF only (mandatory LINEAR modifier).
fn enum_format(fps: u32) -> Vec<u8> {
    use spa::param::video::VideoFormat as F;
    let mut obj = spa::pod::object!(
        spa::utils::SpaTypes::ObjectParamFormat,
        spa::param::ParamType::EnumFormat,
        spa::pod::property!(spa::param::format::FormatProperties::MediaType, Id, spa::param::format::MediaType::Video),
        spa::pod::property!(spa::param::format::FormatProperties::MediaSubtype, Id, spa::param::format::MediaSubtype::Raw),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            F::BGRx,
            F::BGRx,
            F::BGRA,
            F::RGBx,
            F::RGBA
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            spa::utils::Rectangle { width: 1920, height: 1080 },
            spa::utils::Rectangle { width: 1, height: 1 },
            spa::utils::Rectangle { width: 8192, height: 8192 }
        ),
        spa::pod::property!(
            spa::param::format::FormatProperties::VideoFramerate,
            Choice,
            Range,
            Fraction,
            spa::utils::Fraction { num: fps, denom: 1 },
            spa::utils::Fraction { num: 0, denom: 1 },
            spa::utils::Fraction { num: 240, denom: 1 }
        ),
    );
    obj.properties.push(Property {
        key: spa::param::format::FormatProperties::VideoModifier.as_raw(),
        flags: PropertyFlags::MANDATORY,
        value: Value::Long(DRM_FORMAT_MOD_LINEAR),
    });
    pod_bytes(obj)
}

fn buffers_param() -> Vec<u8> {
    let obj = Object {
        type_: spa::sys::SPA_TYPE_OBJECT_ParamBuffers,
        id: spa::param::ParamType::Buffers.as_raw(),
        properties: vec![
            Property::new(
                spa::sys::SPA_PARAM_BUFFERS_buffers,
                Value::Choice(spa::pod::ChoiceValue::Int(spa::utils::Choice(
                    spa::utils::ChoiceFlags::empty(),
                    spa::utils::ChoiceEnum::Range { default: 6, min: 3, max: 16 },
                ))),
            ),
            Property::new(spa::sys::SPA_PARAM_BUFFERS_blocks, Value::Int(1)),
            Property::new(spa::sys::SPA_PARAM_BUFFERS_dataType, Value::Int(1 << spa::sys::SPA_DATA_DmaBuf)),
        ],
    };
    pod_bytes(obj)
}

struct Opts {
    node: u32,
    secs: u64,
    ring: PathBuf,
    seg: u32,
    window: u32,
    encoder: String,
    render: String,
    bitrate_kbps: i64,
    fps: u32,
    exit_on_stdin_eof: bool,
    audio: Vec<String>,
}

fn parse_args() -> Opts {
    let mut o = Opts {
        node: 0,
        secs: 0,
        ring: blaze_core::config::default_ring_dir(),
        seg: 2,
        window: 30,
        encoder: "hevc_vaapi".into(),
        render: "/dev/dri/renderD128".into(),
        bitrate_kbps: 20_000,
        fps: 60,
        exit_on_stdin_eof: false,
        audio: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut val = || it.next().unwrap_or_default();
        match a.as_str() {
            "--node" => o.node = val().parse().unwrap_or(0),
            "--secs" => o.secs = val().parse().unwrap_or(0),
            "--ring" => o.ring = PathBuf::from(val()),
            "--seg" => o.seg = val().parse().unwrap_or(2),
            "--window" => o.window = val().parse().unwrap_or(30),
            "--encoder" => o.encoder = val(),
            "--render" => o.render = val(),
            "--bitrate-kbps" => o.bitrate_kbps = val().parse().unwrap_or(20_000),
            "--fps" => o.fps = val().parse().unwrap_or(60),
            "--exit-on-stdin-eof" => o.exit_on_stdin_eof = true,
            "--audio" => o.audio = val().split(',').filter(|k| !k.is_empty()).map(str::to_owned).collect(),
            other => eprintln!("ignoring unknown argument {other}"),
        }
    }
    if o.node == 0 {
        eprintln!(
            "usage: blaze-capture --node <pipewire node> [--secs N] [--ring DIR] [--seg 2] [--window 30]\n\
             \x20      [--encoder hevc_vaapi] [--render /dev/dri/renderD128] [--bitrate-kbps 20000] [--fps 60]\n\
             \x20      [--audio game,mic]"
        );
        std::process::exit(64);
    }
    o
}

fn fourcc_for(f: spa::param::video::VideoFormat) -> Option<u32> {
    use spa::param::video::VideoFormat as F;
    match f {
        F::BGRx => Some(encoder::DRM_FORMAT_XRGB8888),
        F::BGRA => Some(encoder::DRM_FORMAT_ARGB8888),
        F::RGBx => Some(encoder::DRM_FORMAT_XBGR8888),
        F::RGBA => Some(encoder::DRM_FORMAT_ABGR8888),
        _ => None,
    }
}

fn main() -> Result<(), pw::Error> {
    let o = parse_args();
    unsafe { libc::umask(0o077) }; // every segment file is created 0600
    if let Err(e) = blaze_core::ring::ensure_private_dir(&o.ring) {
        eprintln!("refusing to use ring dir: {e}");
        std::process::exit(1);
    }
    if o.exit_on_stdin_eof {
        // Supervisor died => stdin closes => shut down cleanly through the normal SIGTERM path.
        std::thread::spawn(|| {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
        });
    }
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context.connect_rc(None)?;
    let stream = pw::stream::StreamBox::new(
        &core,
        "blaze-capture",
        properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )?;

    let start = Instant::now();
    let pipeline: Rc<RefCell<Option<Pipeline>>> = Rc::new(RefCell::new(None));
    let failed = Rc::new(RefCell::new(None::<String>));
    let ring = Ring::new(o.ring.clone(), o.seg);
    let (p_param, p_proc, f_param, f_proc) = (pipeline.clone(), pipeline.clone(), failed.clone(), failed.clone());
    let streaming = Rc::new(Cell::new(false));
    let (st_cb, f_state) = (streaming.clone(), failed.clone());
    let audio_kinds = o.audio.clone();
    let (enc_name, render, bitrate, window, fps) = (o.encoder.clone(), o.render.clone(), o.bitrate_kbps, o.window, o.fps as i32);

    let _listener = stream
        .add_local_listener_with_user_data(spa::param::video::VideoInfoRaw::default())
        .state_changed(move |_, _, old, new| {
            eprintln!("pw state: {old:?} -> {new:?}");
            use pw::stream::StreamState as S;
            match new {
                S::Streaming => st_cb.set(true),
                S::Error(e) => {
                    st_cb.set(false);
                    *f_state.borrow_mut() = Some(format!("stream error: {e}"));
                }
                // the source went away after we had frames (output unplugged, compositor restart)
                S::Unconnected if st_cb.get() => {
                    st_cb.set(false);
                    *f_state.borrow_mut() = Some("stream closed by compositor".into());
                }
                S::Paused => st_cb.set(false),
                _ => {}
            }
        })
        .param_changed(move |stream, info, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() || info.parse(param).is_err() {
                return;
            }
            let sz = info.size();
            eprintln!("negotiated {:?} {}x{} modifier {:#x}", info.format(), sz.width, sz.height, info.modifier());
            let Some(fourcc) = fourcc_for(info.format()) else {
                *f_param.borrow_mut() = Some(format!("unsupported pixel format {:?}", info.format()));
                return;
            };
            let cfg = Config {
                render_node: render.clone(),
                encoder: enc_name.clone(),
                bitrate_bps: bitrate * 1000,
                fps,
                width: sz.width as i32,
                height: sz.height as i32,
                drm_fourcc: fourcc,
                ring: Ring::new(ring.dir.clone(), ring.seg_secs),
                window_secs: window,
            };
            // renegotiation (resize/format change): drop the old pipeline first, never keep a stale one
            drop(p_param.borrow_mut().take());
            match Pipeline::new(cfg) {
                Ok(mut p) => {
                    for kind in &audio_kinds {
                        let br = if kind == "mic" { 96_000 } else { 160_000 };
                        if let Err(e) = p.add_audio_track(br) {
                            *f_param.borrow_mut() = Some(format!("audio track {kind}: {e}"));
                            return;
                        }
                    }
                    *p_param.borrow_mut() = Some(p)
                }
                Err(e) => {
                    *f_param.borrow_mut() = Some(format!("pipeline: {e}"));
                    return;
                }
            }
            let buf = buffers_param();
            let mut params = [Pod::from_bytes(&buf).unwrap()];
            if let Err(e) = stream.update_params(&mut params) {
                eprintln!("update_params failed: {e}");
            }
        })
        .process(move |stream, _| {
            let Some(mut b) = stream.dequeue_buffer() else { return };
            let mut guard = p_proc.borrow_mut();
            let Some(p) = guard.as_mut() else { return };
            let d = &b.datas_mut()[0];
            let (fd, stride, offset) = (d.fd() as i32, d.chunk().stride(), d.chunk().offset() as i32);
            let pts = start.elapsed().as_micros() as i64;
            if let Err(e) = p.push_dmabuf(fd, stride, offset, 0, pts) {
                *f_proc.borrow_mut() = Some(e);
            }
        })
        .register()?;

    let fmt = enum_format(o.fps);
    let mut params = [Pod::from_bytes(&fmt).unwrap()];
    stream.connect(
        spa::utils::Direction::Input,
        Some(o.node),
        pw::stream::StreamFlags::AUTOCONNECT,
        &mut params,
    )?;


    // ---- audio streams (one per requested track, same loop thread as video)
    let mut audio_keep: Vec<(pw::stream::StreamBox<'_>, Box<dyn std::any::Any>)> = Vec::new();
    for (idx, kind) in o.audio.iter().enumerate() {
        let mut props = properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Game",
        };
        if kind == "game" {
            props.insert(*pw::keys::STREAM_CAPTURE_SINK, "true"); // monitor of the default output
        }
        let ast = pw::stream::StreamBox::new(&core, &format!("blaze-audio-{kind}"), props)?;
        let (pl, fl) = (pipeline.clone(), failed.clone());
        let listener = ast
            .add_local_listener_with_user_data(())
            .process(move |stream, _| {
                let Some(mut b) = stream.dequeue_buffer() else { return };
                let datas = b.datas_mut();
                let Some(d) = datas.first_mut() else { return };
                let size = d.chunk().size() as usize;
                let Some(bytes) = d.data() else { return };
                let bytes = &bytes[..size.min(bytes.len())];
                let samples: Vec<f32> =
                    bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
                let now = start.elapsed().as_micros() as i64;
                if let Some(p) = pl.borrow_mut().as_mut() {
                    if let Err(e) = p.push_audio(idx, &samples, now) {
                        *fl.borrow_mut() = Some(e);
                    }
                }
            })
            .register()?;
        let mut info = spa::param::audio::AudioInfoRaw::new();
        info.set_format(spa::param::audio::AudioFormat::F32LE);
        info.set_rate(48_000);
        info.set_channels(2);
        let mut position = [0u32; spa::param::audio::MAX_CHANNELS];
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
        info.set_position(position);
        let obj = Object {
            type_: spa::sys::SPA_TYPE_OBJECT_Format,
            id: spa::sys::SPA_PARAM_EnumFormat,
            properties: info.into(),
        };
        let bytes = pod_bytes(obj);
        let mut params = [Pod::from_bytes(&bytes).unwrap()];
        ast.connect(
            spa::utils::Direction::Input,
            None,
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut params,
        )?;
        audio_keep.push((ast, Box::new(listener)));
    }

    // 250 ms tick: heartbeat for static screens, error check, optional deadline.
    let (p_tick, f_tick, st_tick) = (pipeline.clone(), failed.clone(), streaming.clone());
    let ml = mainloop.clone();
    let tick = mainloop.loop_().add_timer(move |_| {
        if let Some(e) = f_tick.borrow().as_ref() {
            eprintln!("fatal: {e}");
            ml.quit();
            return;
        }
        // never re-encode a stale frame once the stream stalled or closed
        if !st_tick.get() {
            // fallthrough to deadline check only
        } else if let Some(p) = p_tick.borrow_mut().as_mut() {
            let now = start.elapsed().as_micros() as i64;
            if let Err(e) = p.heartbeat(now, 250_000) {
                *f_tick.borrow_mut() = Some(e);
            }
        }
        if o.secs > 0 && start.elapsed() >= Duration::from_secs(o.secs) {
            ml.quit();
        }
    });
    tick.update_timer(Some(Duration::from_millis(250)), Some(Duration::from_millis(250))).into_result().ok();
    let _sig: Vec<_> = [pw::loop_::Signal::SIGTERM, pw::loop_::Signal::SIGINT]
        .into_iter()
        .map(|sig| {
            let ml = mainloop.clone();
            mainloop.loop_().add_signal_local(sig, move || ml.quit())
        })
        .collect();
    mainloop.run();

    drop(audio_keep);
    // finalize
    let mut code = 0;
    if let Some(e) = failed.borrow().as_ref() {
        eprintln!("error: {e}");
        code = 1;
    }
    if let Some(mut p) = pipeline.borrow_mut().take() {
        if let Err(e) = p.finish() {
            eprintln!("finish: {e}");
        }
        let c = p.counters.clone();
        let secs = start.elapsed().as_secs_f64();
        println!(
            "done elapsed={secs:.1}s frames_in={} heartbeat={} packets={} segments={} avg_bitrate_kbps={:.0}",
            c.frames_in,
            c.heartbeat_frames,
            c.packets_out,
            c.segments,
            c.bytes_out as f64 * 8.0 / 1000.0 / secs
        );
    }
    // distinct exit code lets the daemon restart us when the source vanished
    std::process::exit(if code != 0 { 2 } else { 0 });
}
