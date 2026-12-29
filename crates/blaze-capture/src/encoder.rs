//! DMA-BUF -> VAAPI/NV12 -> HEVC/H.264 -> segmented MPEG-TS ring.
//!
//! All unsafe libav FFI is confined to this file. Frame path (zero CPU copies on
//! the Intel/AMD iGPU path):
//!   PipeWire DMA-BUF (AVFrame DRM_PRIME) -> hwmap(vaapi) -> scale_vaapi(nv12)
//!   -> hevc_vaapi -> mpegts segment writer (`blaze_core::ring` contract).

use blaze_core::ring::Ring;
use ffmpeg_sys_next as ff;
use ff::{AVPixelFormat as Pix, AVPictureType as Pic};
use std::ffi::{c_void, CString};
use std::os::fd::{BorrowedFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::ptr::{null, null_mut};

const AVERROR_EAGAIN: i32 = -11;
const AVERROR_EOF: i32 = -541_478_725;

pub struct Config {
    pub render_node: String,
    pub encoder: String,
    pub bitrate_bps: i64,
    pub fps: i32,
    pub width: i32,
    pub height: i32,
    pub out_width: i32,
    pub out_height: i32,
    pub drm_fourcc: u32,
    pub ring: Ring,
    pub window_secs: u32,
}

#[derive(Default, Debug, Clone)]
pub struct Counters {
    pub frames_in: u64,
    pub heartbeat_frames: u64,
    pub packets_out: u64,
    pub segments: u64,
    pub bytes_out: u64,
}

pub const DRM_FORMAT_XRGB8888: u32 = 0x3432_5258;
pub const DRM_FORMAT_ARGB8888: u32 = 0x3432_5241;
pub const DRM_FORMAT_XBGR8888: u32 = 0x3432_4258;
pub const DRM_FORMAT_ABGR8888: u32 = 0x3432_4241;

fn sw_format(fourcc: u32) -> Result<Pix, String> {
    Ok(match fourcc {
        DRM_FORMAT_XRGB8888 => Pix::AV_PIX_FMT_BGR0,
        DRM_FORMAT_ARGB8888 => Pix::AV_PIX_FMT_BGRA,
        DRM_FORMAT_XBGR8888 => Pix::AV_PIX_FMT_RGB0,
        DRM_FORMAT_ABGR8888 => Pix::AV_PIX_FMT_RGBA,
        other => return Err(format!("unsupported DRM fourcc {other:#x}")),
    })
}

fn err_str(code: i32) -> String {
    let mut buf = [0 as std::ffi::c_char; 128];
    unsafe { ff::av_strerror(code, buf.as_mut_ptr(), buf.len()) };
    let s = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) };
    format!("{} ({code})", s.to_string_lossy())
}

fn check(code: i32, what: &str) -> Result<i32, String> {
    if code < 0 {
        Err(format!("{what}: {}", err_str(code)))
    } else {
        Ok(code)
    }
}

unsafe extern "C" fn free_drm_desc(_opaque: *mut c_void, data: *mut u8) {
    let desc = Box::from_raw(data as *mut ff::AVDRMFrameDescriptor);
    if desc.objects[0].fd >= 0 {
        drop(OwnedFd::from_raw_fd(desc.objects[0].fd)); // closes our dup
    }
}

unsafe fn free_audio(a: &mut AudioEnc) {
    ff::av_packet_free(&mut a.pkt);
    ff::av_frame_free(&mut a.frame);
    ff::avcodec_free_context(&mut a.enc);
}

struct Segmenter {
    ring: Ring,
    seq: u64,
    oc: *mut ff::AVFormatContext,
    part: PathBuf,
    done: PathBuf,
    start_pts_us: i64,
    bytes_in_seg: u64,
}

const AUDIO_RATE: i32 = 48_000;
const AAC_FRAME: usize = 1024;
/// Maximum forward gap padded with zeros on wake-up (2 seconds) before hard resync.
const MAX_PAD_GAP_SAMPLES: i64 = (AUDIO_RATE as i64) * 2;
/// Stale-PTS threshold behind segment start (500 ms) before advancing silence cursor.
const STALE_SEG_LAG_SAMPLES: i64 = (AUDIO_RATE as i64) / 2;

#[derive(Debug, PartialEq, Eq)]
enum AudioSyncAction {
    /// Start timeline at `start_pts` (first chunk).
    Init { start_pts: i64 },
    /// Append incoming samples directly to existing timeline (normal jitter / monotonic clamp).
    Append,
    /// Pad `zeros` silent samples before incoming chunk so `amix` sees a contiguous timeline without holes.
    PadZeros { zeros: usize },
    /// Clear pending buffer and hard-resync to `new_pts` (large >2s pause/discontinuity).
    HardResync { new_pts: i64 },
}

fn plan_audio_sync(
    expected_pts: Option<i64>,
    chunk_start_raw: i64,
    min_valid_pts: i64,
) -> AudioSyncAction {
    let chunk_start = chunk_start_raw.max(min_valid_pts);
    let Some(expected) = expected_pts else {
        return AudioSyncAction::Init { start_pts: chunk_start };
    };
    let gap = chunk_start - expected;
    if gap > MAX_PAD_GAP_SAMPLES {
        AudioSyncAction::HardResync { new_pts: chunk_start }
    } else if gap > (AUDIO_RATE as i64 / 20) {
        AudioSyncAction::PadZeros { zeros: gap as usize }
    } else {
        AudioSyncAction::Append
    }
}

#[derive(Debug, PartialEq, Eq)]
struct IdleSilencePlan {
    reset_to_pts: Option<i64>,
    zeros: usize,
}

fn plan_idle_silence(
    next_pts: Option<i64>,
    pending_len: usize,
    last_encoded_pts: Option<i64>,
    seg_start_pts: i64,
    safe_target_pts: i64,
) -> IdleSilencePlan {
    let floor_pts = last_encoded_pts
        .map(|p| p + AAC_FRAME as i64)
        .unwrap_or(seg_start_pts)
        .max(seg_start_pts);
    let (reset_to_pts, cur_pts) = match next_pts {
        None => (Some(floor_pts), floor_pts),
        Some(p) => {
            let cur = p + pending_len as i64;
            if cur + STALE_SEG_LAG_SAMPLES < seg_start_pts {
                // Historical PTS from pre-keyframe audio or pre-pause interval: advance cleanly to segment start.
                (Some(floor_pts), floor_pts)
            } else {
                (None, cur)
            }
        }
    };
    let zeros = if safe_target_pts > cur_pts {
        ((safe_target_pts - cur_pts) as usize).min((AUDIO_RATE as usize) / 2)
    } else {
        0
    };
    IdleSilencePlan { reset_to_pts, zeros }
}

struct AudioEnc {
    enc: *mut ff::AVCodecContext,
    frame: *mut ff::AVFrame,
    pkt: *mut ff::AVPacket,
    /// per-channel samples waiting for a full AAC frame
    pending: [Vec<f32>; 2],
    /// pts (in samples) of the first pending sample; None until the first chunk arrives
    next_pts: Option<i64>,
    /// wall-clock microsecond of last real PipeWire audio chunk (for idle silence fill)
    last_audio_us: Option<i64>,
    /// last encoded AAC frame PTS (guarantees strictly monotonic timestamps)
    last_encoded_pts: Option<i64>,
    stream_index: i32,
}

pub struct Pipeline {
    audio: Vec<AudioEnc>,
    cfg: Config,
    drm_dev: *mut ff::AVBufferRef,
    drm_frames: *mut ff::AVBufferRef,
    graph: *mut ff::AVFilterGraph,
    src: *mut ff::AVFilterContext,
    sink: *mut ff::AVFilterContext,
    enc: *mut ff::AVCodecContext,
    pkt: *mut ff::AVPacket,
    filt: *mut ff::AVFrame,
    last: *mut ff::AVFrame,
    seg: Segmenter,
    want_key: bool,
    last_encode_pts_us: i64,
    pub counters: Counters,
}

impl Pipeline {
    pub fn new(cfg: Config) -> Result<Pipeline, String> {
        unsafe { Self::build(cfg) }
    }

    /// Builds the pipeline. The `Pipeline` value exists from the first line, with every
    /// libav pointer null, so an early `?` return frees whatever was already allocated.
    unsafe fn build(cfg: Config) -> Result<Pipeline, String> {
        if cfg.width <= 0 || cfg.height <= 0 || cfg.width > 16384 || cfg.height > 16384 {
            return Err(format!("invalid capture size {}x{}", cfg.width, cfg.height));
        }
        if cfg.out_width <= 0 || cfg.out_height <= 0 || cfg.out_width > 16384 || cfg.out_height > 16384 {
            return Err(format!("invalid output size {}x{}", cfg.out_width, cfg.out_height));
        }
        let sw = sw_format(cfg.drm_fourcc)?;
        let node = CString::new(cfg.render_node.clone()).map_err(|_| "render node contains NUL")?;
        let name = CString::new(cfg.encoder.clone()).map_err(|_| "encoder name contains NUL")?;
        let bitrate = cfg.bitrate_bps;
        let (width, height, out_width, out_height, fps) =
            (cfg.width, cfg.height, cfg.out_width, cfg.out_height, cfg.fps);
        let rb = i32::try_from(bitrate).map_err(|_| "bitrate too large")?;
        let seg = Segmenter {
            seq: cfg.ring.list().last().map(|s| s.seq + 2).unwrap_or(1), // +2 leaves a gap after a restart
            ring: Ring::new(cfg.ring.dir.clone(), cfg.ring.seg_secs),
            oc: null_mut(),
            part: PathBuf::new(),
            done: PathBuf::new(),
            start_pts_us: 0,
            bytes_in_seg: 0,
        };
        let fourcc = cfg.drm_fourcc;
        let mut p = Pipeline {
            audio: Vec::new(),
            cfg,
            drm_dev: null_mut(),
            drm_frames: null_mut(),
            graph: null_mut(),
            src: null_mut(),
            sink: null_mut(),
            enc: null_mut(),
            pkt: ff::av_packet_alloc(),
            filt: ff::av_frame_alloc(),
            last: null_mut(),
            seg,
            want_key: true,
            last_encode_pts_us: i64::MIN,
            counters: Counters::default(),
        };
        let _ = fourcc;
        if p.pkt.is_null() || p.filt.is_null() {
            return Err("out of memory".into());
        }

        check(
            ff::av_hwdevice_ctx_create(&mut p.drm_dev, ff::AVHWDeviceType::AV_HWDEVICE_TYPE_DRM, node.as_ptr(), null_mut(), 0),
            "open DRM device",
        )?;
        p.drm_frames = ff::av_hwframe_ctx_alloc(p.drm_dev);
        if p.drm_frames.is_null() {
            return Err("av_hwframe_ctx_alloc failed".into());
        }
        let fc = (*p.drm_frames).data as *mut ff::AVHWFramesContext;
        (*fc).format = Pix::AV_PIX_FMT_DRM_PRIME;
        (*fc).sw_format = sw;
        (*fc).width = width;
        (*fc).height = height;
        check(ff::av_hwframe_ctx_init(p.drm_frames), "init DRM frames ctx")?;

        // ---- filter graph: drm_prime -> vaapi -> nv12
        p.graph = ff::avfilter_graph_alloc();
        let buffer = ff::avfilter_get_by_name(c"buffer".as_ptr());
        let bsink = ff::avfilter_get_by_name(c"buffersink".as_ptr());
        if p.graph.is_null() || buffer.is_null() || bsink.is_null() {
            return Err("libavfilter lacks buffer/buffersink".into());
        }
        p.src = ff::avfilter_graph_alloc_filter(p.graph, buffer, c"in".as_ptr());
        if p.src.is_null() {
            return Err("alloc buffer filter failed".into());
        }
        let params = ff::av_buffersrc_parameters_alloc();
        if params.is_null() {
            return Err("out of memory".into());
        }
        (*params).format = Pix::AV_PIX_FMT_DRM_PRIME as i32;
        (*params).width = width;
        (*params).height = height;
        (*params).time_base = ff::AVRational { num: 1, den: 1_000_000 };
        (*params).frame_rate = ff::AVRational { num: fps, den: 1 };
        (*params).hw_frames_ctx = p.drm_frames;
        let r = ff::av_buffersrc_parameters_set(p.src, params);
        ff::av_free(params as *mut c_void);
        check(r, "buffersrc params")?;
        check(ff::avfilter_init_str(p.src, null()), "init buffersrc")?;
        check(
            ff::avfilter_graph_create_filter(&mut p.sink, bsink, c"out".as_ptr(), null(), null_mut(), p.graph),
            "create buffersink",
        )?;

        let mut outputs = ff::avfilter_inout_alloc();
        let mut inputs = ff::avfilter_inout_alloc();
        if outputs.is_null() || inputs.is_null() {
            ff::avfilter_inout_free(&mut inputs);
            ff::avfilter_inout_free(&mut outputs);
            return Err("out of memory".into());
        }
        (*outputs).name = ff::av_strdup(c"in".as_ptr());
        (*outputs).filter_ctx = p.src;
        (*outputs).pad_idx = 0;
        (*outputs).next = null_mut();
        (*inputs).name = ff::av_strdup(c"out".as_ptr());
        (*inputs).filter_ctx = p.sink;
        (*inputs).pad_idx = 0;
        (*inputs).next = null_mut();
        let desc_str = if out_width != width || out_height != height {
            format!("hwmap=derive_device=vaapi,scale_vaapi=w={out_width}:h={out_height}:format=nv12")
        } else {
            "hwmap=derive_device=vaapi,scale_vaapi=format=nv12".to_string()
        };
        let desc = CString::new(desc_str).map_err(|_| "filter graph string contains NUL")?;
        let r = ff::avfilter_graph_parse_ptr(p.graph, desc.as_ptr(), &mut inputs, &mut outputs, null_mut());
        ff::avfilter_inout_free(&mut inputs);
        ff::avfilter_inout_free(&mut outputs);
        check(r, "parse filter graph")?;
        check(ff::avfilter_graph_config(p.graph, null_mut()), "configure filter graph")?;

        // ---- encoder
        let codec = ff::avcodec_find_encoder_by_name(name.as_ptr());
        if codec.is_null() {
            return Err(format!("encoder {} not available in this ffmpeg", p.cfg.encoder));
        }
        p.enc = ff::avcodec_alloc_context3(codec);
        if p.enc.is_null() {
            return Err("out of memory".into());
        }
        let enc = p.enc;
        (*enc).width = out_width;
        (*enc).height = out_height;
        (*enc).pix_fmt = Pix::AV_PIX_FMT_VAAPI;
        (*enc).time_base = ff::AVRational { num: 1, den: 1_000_000 };
        (*enc).framerate = ff::AVRational { num: fps, den: 1 };
        (*enc).bit_rate = bitrate;
        (*enc).rc_max_rate = bitrate;
        (*enc).rc_buffer_size = rb;
        (*enc).gop_size = 100_000; // keyframes are forced at segment boundaries
        (*enc).max_b_frames = 0;
        let sink_frames = ff::av_buffersink_get_hw_frames_ctx(p.sink);
        if sink_frames.is_null() {
            return Err("filter graph produced no VAAPI frames context".into());
        }
        (*enc).hw_frames_ctx = ff::av_buffer_ref(sink_frames);
        check(ff::avcodec_open2(enc, codec, null_mut()), "open encoder")?;
        Ok(p)
    }

    /// Feed one DMA-BUF frame (fd is duplicated; caller may requeue the PipeWire buffer).
    pub fn push_dmabuf(&mut self, fd: RawFd, stride: i32, offset: i32, modifier: u64, pts_us: i64) -> Result<(), String> {
        if stride <= 0 || offset < 0 || (stride as i64) < (self.cfg.width as i64) * 4 {
            return Err(format!("bad DMA-BUF layout (stride {stride}, offset {offset})"));
        }
        unsafe {
            let mut f = ff::av_frame_alloc();
            if f.is_null() {
                return Err("out of memory".into());
            }
            let dup = match BorrowedFd::borrow_raw(fd).try_clone_to_owned() {
                Ok(d) => d,
                Err(e) => {
                    ff::av_frame_free(&mut f);
                    return Err(format!("dup fd: {e}"));
                }
            };
            let mut desc: Box<ff::AVDRMFrameDescriptor> = Box::new(std::mem::zeroed());
            desc.nb_objects = 1;
            desc.objects[0].fd = dup.into_raw_fd();
            desc.objects[0].size = (stride as usize) * (self.cfg.height as usize) + offset as usize;
            desc.objects[0].format_modifier = modifier;
            desc.nb_layers = 1;
            desc.layers[0].format = self.cfg.drm_fourcc;
            desc.layers[0].nb_planes = 1;
            desc.layers[0].planes[0].object_index = 0;
            desc.layers[0].planes[0].offset = offset as isize;
            desc.layers[0].planes[0].pitch = stride as isize;
            let desc_ptr = Box::into_raw(desc);

            let buf = ff::av_buffer_create(
                desc_ptr as *mut u8,
                std::mem::size_of::<ff::AVDRMFrameDescriptor>(),
                Some(free_drm_desc),
                null_mut(),
                0,
            );
            if buf.is_null() {
                free_drm_desc(null_mut(), desc_ptr as *mut u8); // closes the dup, frees the box
                ff::av_frame_free(&mut f);
                return Err("out of memory".into());
            }
            (*f).format = Pix::AV_PIX_FMT_DRM_PRIME as i32;
            (*f).width = self.cfg.width;
            (*f).height = self.cfg.height;
            (*f).pts = pts_us;
            (*f).data[0] = desc_ptr as *mut u8;
            (*f).buf[0] = buf; // frame now owns desc + fd
            (*f).hw_frames_ctx = ff::av_buffer_ref(self.drm_frames);
            let r = ff::av_buffersrc_add_frame_flags(self.src, f, 0);
            ff::av_frame_free(&mut f);
            check(r, "buffersrc add frame")?;
            self.counters.frames_in += 1;
            self.drain_filter()
        }
    }

    unsafe fn drain_filter(&mut self) -> Result<(), String> {
        loop {
            let r = ff::av_buffersink_get_frame(self.sink, self.filt);
            if r == AVERROR_EAGAIN || r == AVERROR_EOF {
                return Ok(());
            }
            check(r, "buffersink get frame")?;
            // keep the converted NV12 surface for idle-screen heartbeats
            if !self.last.is_null() {
                ff::av_frame_free(&mut self.last);
            }
            self.last = ff::av_frame_clone(self.filt);
            let pts = (*self.filt).pts;
            let res = self.encode(self.filt, pts);
            ff::av_frame_unref(self.filt);
            res?;
        }
    }

    /// Static screen: re-encode the last converted frame at a low rate so
    /// segments keep closing, and pad silent AAC frames for any idle/suspended
    /// PipeWire audio track so MPEG-TS segments always carry valid continuous audio.
    pub fn heartbeat(&mut self, now_us: i64, min_gap_us: i64) -> Result<(), String> {
        if !self.last.is_null() && now_us - self.last_encode_pts_us >= min_gap_us {
            unsafe {
                let f = ff::av_frame_clone(self.last);
                (*f).pts = now_us;
                let r = self.encode(f, now_us);
                let mut f = f;
                ff::av_frame_free(&mut f);
                if r.is_ok() {
                    self.counters.heartbeat_frames += 1;
                }
                r?;
            }
        }
        self.fill_idle_audio_silence(now_us)?;
        Ok(())
    }

    /// Emit silence up to `now_us - 100ms` for any audio track that hasn't received
    /// PipeWire callbacks recently (e.g. suspended desktop sink while talking on mic).
    fn fill_idle_audio_silence(&mut self, now_us: i64) -> Result<(), String> {
        if self.seg.oc.is_null() || now_us < 150_000 {
            return Ok(());
        }
        let safe_target_pts = (now_us - 100_000) * AUDIO_RATE as i64 / 1_000_000;
        let seg_start_pts = self.seg.start_pts_us * AUDIO_RATE as i64 / 1_000_000;
        for track in 0..self.audio.len() {
            let need_zeros = {
                let a = &mut self.audio[track];
                let idle = a.last_audio_us.map_or(true, |t| now_us - t >= 300_000);
                if !idle {
                    0usize
                } else {
                    let plan = plan_idle_silence(
                        a.next_pts,
                        a.pending[0].len(),
                        a.last_encoded_pts,
                        seg_start_pts,
                        safe_target_pts,
                    );
                    if let Some(reset_pts) = plan.reset_to_pts {
                        a.pending[0].clear();
                        a.pending[1].clear();
                        a.next_pts = Some(reset_pts);
                    }
                    plan.zeros
                }
            };
            if need_zeros > 0 {
                let a = &mut self.audio[track];
                a.pending[0].resize(a.pending[0].len() + need_zeros, 0.0);
                a.pending[1].resize(a.pending[1].len() + need_zeros, 0.0);
                unsafe {
                    while self.audio[track].pending[0].len() >= AAC_FRAME {
                        self.encode_audio_frame(track)?;
                    }
                }
            }
        }
        Ok(())
    }

    unsafe fn encode(&mut self, frame: *mut ff::AVFrame, pts_us: i64) -> Result<(), String> {
        let seg_us = self.cfg.ring.seg_secs as i64 * 1_000_000;
        if self.seg.oc.is_null() || pts_us - self.seg.start_pts_us >= seg_us {
            self.want_key = true;
        }
        (*frame).pict_type = if self.want_key { Pic::AV_PICTURE_TYPE_I } else { Pic::AV_PICTURE_TYPE_NONE };
        self.last_encode_pts_us = pts_us;
        check(ff::avcodec_send_frame(self.enc, frame), "send frame")?;
        self.drain_packets()
    }

    unsafe fn drain_packets(&mut self) -> Result<(), String> {
        loop {
            let r = ff::avcodec_receive_packet(self.enc, self.pkt);
            if r == AVERROR_EAGAIN || r == AVERROR_EOF {
                return Ok(());
            }
            check(r, "receive packet")?;
            let is_key = (*self.pkt).flags & ff::AV_PKT_FLAG_KEY as i32 != 0;
            if is_key && (self.want_key || self.seg.oc.is_null()) {
                self.roll_segment((*self.pkt).pts)?;
                self.want_key = false;
            }
            if self.seg.oc.is_null() {
                ff::av_packet_unref(self.pkt);
                continue; // wait for the first keyframe
            }
            let st = *(*self.seg.oc).streams;
            ff::av_packet_rescale_ts(self.pkt, (*self.enc).time_base, (*st).time_base);
            (*self.pkt).stream_index = 0;
            self.counters.packets_out += 1;
            self.counters.bytes_out += (*self.pkt).size as u64;
            self.seg.bytes_in_seg += (*self.pkt).size as u64;
            let w = ff::av_interleaved_write_frame(self.seg.oc, self.pkt);
            check(w, "write packet")?;
        }
    }

    unsafe fn close_segment(&mut self) {
        if self.seg.oc.is_null() {
            return;
        }
        ff::av_write_trailer(self.seg.oc);
        ff::avio_closep(&mut (*self.seg.oc).pb);
        ff::avformat_free_context(self.seg.oc);
        self.seg.oc = null_mut();
        match std::fs::rename(&self.seg.part, &self.seg.done) {
            Ok(()) => self.counters.segments += 1,
            Err(e) => eprintln!("segment rename failed: {e}"),
        }
        self.seg.seq += 1;
        self.seg.ring.prune(self.cfg.window_secs);
    }

    unsafe fn roll_segment(&mut self, pkt_pts_us: i64) -> Result<(), String> {
        self.close_segment();
        blaze_core::ring::ensure_private_dir(&self.seg.ring.dir).map_err(|e| e.to_string())?;
        self.seg.done = self.seg.ring.dir.join(format!("seg_{:010}.ts", self.seg.seq));
        self.seg.part = self.seg.ring.dir.join(format!("seg_{:010}.ts.part", self.seg.seq));
        let path = CString::new(self.seg.part.to_string_lossy().as_bytes()).map_err(|_| "path contains NUL")?;
        let mut oc = null_mut();
        check(
            ff::avformat_alloc_output_context2(&mut oc, null(), c"mpegts".as_ptr(), path.as_ptr()),
            "alloc mpegts muxer",
        )?;
        let res = (|| -> Result<(), String> {
            let st = ff::avformat_new_stream(oc, null());
            if st.is_null() {
                return Err("new stream failed".into());
            }
            check(ff::avcodec_parameters_from_context((*st).codecpar, self.enc), "copy codec params")?;
            (*st).time_base = ff::AVRational { num: 1, den: 90_000 };
            check(ff::avio_open(&mut (*oc).pb, path.as_ptr(), ff::AVIO_FLAG_WRITE as i32), "open segment file")?;
            for a in &self.audio {
                let ast = ff::avformat_new_stream(oc, null());
                if ast.is_null() {
                    return Err("new audio stream failed".into());
                }
                check(ff::avcodec_parameters_from_context((*ast).codecpar, a.enc), "copy audio params")?;
                (*ast).time_base = ff::AVRational { num: 1, den: 90_000 };
            }
            check(ff::avformat_write_header(oc, null_mut()), "write segment header")?;
            Ok(())
        })();
        if let Err(e) = res {
            if !(*oc).pb.is_null() {
                ff::avio_closep(&mut (*oc).pb);
            }
            ff::avformat_free_context(oc);
            let _ = std::fs::remove_file(&self.seg.part);
            return Err(e);
        }
        self.seg.oc = oc;
        self.seg.start_pts_us = pkt_pts_us;
        self.seg.bytes_in_seg = 0;
        Ok(())
    }

    /// Add an AAC stereo track (48 kHz). Must be called before the first segment opens.
    pub fn add_audio_track(&mut self, bitrate_bps: i64) -> Result<usize, String> {
        unsafe {
            if !self.seg.oc.is_null() {
                return Err("audio tracks must be added before recording starts".into());
            }
            let codec = ff::avcodec_find_encoder_by_name(c"aac".as_ptr());
            if codec.is_null() {
                return Err("aac encoder not available in this ffmpeg".into());
            }
            let enc = ff::avcodec_alloc_context3(codec);
            if enc.is_null() {
                return Err("out of memory".into());
            }
            let mut a = AudioEnc {
                enc,
                frame: ff::av_frame_alloc(),
                pkt: ff::av_packet_alloc(),
                pending: [Vec::new(), Vec::new()],
                next_pts: None,
                last_audio_us: None,
                last_encoded_pts: None,
                stream_index: self.audio.len() as i32 + 1,
            };
            (*enc).sample_rate = AUDIO_RATE;
            (*enc).sample_fmt = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP;
            (*enc).bit_rate = bitrate_bps;
            (*enc).time_base = ff::AVRational { num: 1, den: AUDIO_RATE };
            ff::av_channel_layout_default(&mut (*enc).ch_layout, 2);
            let r = ff::avcodec_open2(enc, codec, null_mut());
            if a.frame.is_null() || a.pkt.is_null() || r < 0 {
                free_audio(&mut a);
                return Err(if r < 0 { format!("open aac: {}", err_str(r)) } else { "out of memory".into() });
            }
            self.audio.push(a);
            Ok(self.audio.len() - 1)
        }
    }

    /// Feed interleaved stereo f32 samples that were captured ending at `now_us`.
    pub fn push_audio(&mut self, track: usize, interleaved: &[f32], now_us: i64) -> Result<(), String> {
        let n = interleaved.len() / 2;
        if n == 0 || track >= self.audio.len() {
            return Ok(());
        }
        unsafe {
            let (left, right) = {
                let a = &mut self.audio[track];
                a.last_audio_us = Some(now_us);
                let min_valid_pts = a.last_encoded_pts.map(|p| p + AAC_FRAME as i64).unwrap_or(0);
                let chunk_start_raw = now_us * AUDIO_RATE as i64 / 1_000_000 - n as i64;
                let expected = a.next_pts.map(|p| p + a.pending[0].len() as i64);
                match plan_audio_sync(expected, chunk_start_raw, min_valid_pts) {
                    AudioSyncAction::Init { start_pts } => a.next_pts = Some(start_pts),
                    AudioSyncAction::Append => {}
                    AudioSyncAction::PadZeros { zeros } => {
                        a.pending[0].resize(a.pending[0].len() + zeros, 0.0);
                        a.pending[1].resize(a.pending[1].len() + zeros, 0.0);
                    }
                    AudioSyncAction::HardResync { new_pts } => {
                        a.pending[0].clear();
                        a.pending[1].clear();
                        a.next_pts = Some(new_pts);
                    }
                }
                for fr in interleaved.chunks_exact(2) {
                    a.pending[0].push(fr[0]);
                    a.pending[1].push(fr[1]);
                }
                (a.pending[0].len(), a.pending[1].len())
            };
            debug_assert_eq!(left, right);
            while self.audio[track].pending[0].len() >= AAC_FRAME {
                self.encode_audio_frame(track)?;
            }
        }
        Ok(())
    }

    unsafe fn encode_audio_frame(&mut self, track: usize) -> Result<(), String> {
        let a = &mut self.audio[track];
        let f = a.frame;
        (*f).nb_samples = AAC_FRAME as i32;
        (*f).format = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP as i32;
        (*f).sample_rate = AUDIO_RATE;
        check(ff::av_channel_layout_copy(&mut (*f).ch_layout, &(*a.enc).ch_layout), "audio layout")?;
        check(ff::av_frame_get_buffer(f, 0), "audio frame buffer")?;
        for ch in 0..2 {
            let dst = std::slice::from_raw_parts_mut(*(*f).extended_data.add(ch) as *mut f32, AAC_FRAME);
            dst.copy_from_slice(&a.pending[ch][..AAC_FRAME]);
            a.pending[ch].drain(..AAC_FRAME);
        }
        let min_pts = a.last_encoded_pts.map(|p| p + AAC_FRAME as i64).unwrap_or(0);
        let pts = a.next_pts.unwrap_or(min_pts).max(min_pts);
        (*f).pts = pts;
        a.last_encoded_pts = Some(pts);
        a.next_pts = Some(pts + AAC_FRAME as i64);
        let r = ff::avcodec_send_frame(a.enc, f);
        ff::av_frame_unref(f);
        check(r, "send audio frame")?;
        loop {
            let r = ff::avcodec_receive_packet(a.enc, a.pkt);
            if r == AVERROR_EAGAIN || r == AVERROR_EOF {
                return Ok(());
            }
            check(r, "receive audio packet")?;
            if self.seg.oc.is_null() {
                ff::av_packet_unref(a.pkt); // before the first video keyframe
                continue;
            }
            let st = *(*self.seg.oc).streams.add(a.stream_index as usize);
            ff::av_packet_rescale_ts(a.pkt, (*a.enc).time_base, (*st).time_base);
            (*a.pkt).stream_index = a.stream_index;
            check(ff::av_interleaved_write_frame(self.seg.oc, a.pkt), "write audio packet")?;
        }
    }

    /// Flush encoder and finalize the in-progress segment.
    pub fn finish(&mut self) -> Result<(), String> {
        unsafe {
            let _ = ff::avcodec_send_frame(self.enc, null());
            let r = self.drain_packets();
            self.close_segment();
            r
        }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        unsafe {
            self.close_segment();
            for a in &mut self.audio {
                free_audio(a);
            }
            ff::av_packet_free(&mut self.pkt);
            ff::av_frame_free(&mut self.filt);
            ff::av_frame_free(&mut self.last);
            ff::avcodec_free_context(&mut self.enc);
            ff::avfilter_graph_free(&mut self.graph);
            ff::av_buffer_unref(&mut self.drm_frames);
            ff::av_buffer_unref(&mut self.drm_dev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_sync_pads_idle_wakeup_gap_and_keeps_pts_monotonic() {
        // Initial chunk initializes timeline
        assert_eq!(plan_audio_sync(None, 4800, 0), AudioSyncAction::Init { start_pts: 4800 });

        // Normal 20ms jitter -> append directly without gap or resync
        assert_eq!(plan_audio_sync(Some(48_000), 48_960, 47_000), AudioSyncAction::Append);

        // Idle-to-active wake-up: 200ms (9600 samples) gap -> MUST pad zeros instead of jumping PTS!
        assert_eq!(
            plan_audio_sync(Some(48_000), 57_600, 47_000),
            AudioSyncAction::PadZeros { zeros: 9600 }
        );

        // Late chunk behind current cursor -> keep monotonic timeline (Append, never jump backwards)
        assert_eq!(plan_audio_sync(Some(50_000), 40_000, 49_000), AudioSyncAction::Append);

        // Huge >2s pause discontinuity -> hard resync forward
        assert_eq!(
            plan_audio_sync(Some(48_000), 200_000, 47_000),
            AudioSyncAction::HardResync { new_pts: 200_000 }
        );
    }

    #[test]
    fn idle_silence_advances_stale_pts_to_segment_start() {
        // Fresh track with no prior audio starts at seg_start_pts (480_000 = 10s) and fills up to target
        let p0 = plan_idle_silence(None, 0, None, 480_000, 490_000);
        assert_eq!(p0, IdleSilencePlan { reset_to_pts: Some(480_000), zeros: 10_000 });

        // Audio arrived pre-keyframe or pre-pause at t=1s (48_000), new segment rolled at t=10s (480_000):
        // MUST advance to seg_start_pts instead of emitting historical bursts from t=1s!
        let p_stale = plan_idle_silence(Some(48_000), 512, Some(46_976), 480_000, 492_000);
        assert_eq!(p_stale, IdleSilencePlan { reset_to_pts: Some(480_000), zeros: 12_000 });

        // Normal ongoing segment (cur within 500ms of seg_start): continues smoothly without reset
        let p_ok = plan_idle_silence(Some(480_000), 512, Some(478_976), 480_000, 490_000);
        assert_eq!(p_ok, IdleSilencePlan { reset_to_pts: None, zeros: 9_488 });
    }
}
