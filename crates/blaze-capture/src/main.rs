//! blaze-capture: PipeWire DMA-BUF screencast consumer (stage A: negotiation check).

use pipewire as pw;
use pw::{properties::properties, spa};
use spa::pod::{Object, Pod, Property, PropertyFlags, Value};
use std::cell::{Cell, RefCell};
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
fn enum_format() -> Vec<u8> {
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
            spa::utils::Fraction { num: 60, denom: 1 },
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

/// Buffers: ask for DMA-BUF data type, a few buffers so we can hold one while encoding.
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

#[derive(Default)]
struct Stats {
    frames: u64,
    first: Option<Instant>,
    last_desc: String,
}

fn main() -> Result<(), pw::Error> {
    let mut node: Option<u32> = None;
    let mut secs = 5u64;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--node" => node = it.next().and_then(|v| v.parse().ok()),
            "--secs" => secs = it.next().and_then(|v| v.parse().ok()).unwrap_or(5),
            _ => {}
        }
    }
    let Some(node) = node else {
        eprintln!("usage: blaze-capture --node <pipewire node id> [--secs N]");
        std::process::exit(64);
    };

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

    let stats = Rc::new(RefCell::new(Stats::default()));
    let format_seen = Rc::new(Cell::new(false));
    let s2 = stats.clone();
    let f2 = format_seen.clone();

    let _listener = stream
        .add_local_listener_with_user_data(spa::param::video::VideoInfoRaw::default())
        .state_changed(|_, _, old, new| eprintln!("state: {old:?} -> {new:?}"))
        .param_changed(move |stream, info, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() {
                return;
            }
            if info.parse(param).is_err() {
                return;
            }
            let sz = info.size();
            eprintln!(
                "negotiated: {:?} {}x{} fps {}/{} modifier {:#x}",
                info.format(),
                sz.width,
                sz.height,
                info.framerate().num,
                info.framerate().denom,
                info.modifier()
            );
            f2.set(true);
            let buf = buffers_param();
            let mut params = [Pod::from_bytes(&buf).unwrap()];
            if let Err(e) = stream.update_params(&mut params) {
                eprintln!("update_params failed: {e}");
            }
        })
        .process(move |stream, _| {
            let Some(mut b) = stream.dequeue_buffer() else { return };
            let mut st = s2.borrow_mut();
            st.first.get_or_insert_with(Instant::now);
            st.frames += 1;
            if st.frames == 1 {
                let d = &b.datas_mut()[0];
                st.last_desc = format!(
                    "data type {:?} fd {} stride {} offset {} size {}",
                    d.type_(),
                    d.fd(),
                    d.chunk().stride(),
                    d.chunk().offset(),
                    d.chunk().size()
                );
            }
        })
        .register()?;

    let fmt = enum_format();
    let mut params = [Pod::from_bytes(&fmt).unwrap()];
    stream.connect(
        spa::utils::Direction::Input,
        Some(node),
        pw::stream::StreamFlags::AUTOCONNECT,
        &mut params,
    )?;

    let ml = mainloop.clone();
    let timer = mainloop.loop_().add_timer(move |_| ml.quit());
    timer.update_timer(Some(Duration::from_secs(secs)), None).into_result().ok();
    mainloop.run();

    let st = stats.borrow();
    let elapsed = st.first.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
    println!(
        "format_negotiated={} frames={} approx_fps={:.1} first_buffer=[{}]",
        format_seen.get(),
        st.frames,
        if elapsed > 0.0 { st.frames as f64 / elapsed } else { 0.0 },
        st.last_desc
    );
    Ok(())
}
