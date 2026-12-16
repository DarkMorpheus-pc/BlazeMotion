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
    let mut buf = [0i8; 128];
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

struct Segmenter {
    ring: Ring,
    seq: u64,
    oc: *mut ff::AVFormatContext,
    part: PathBuf,
    done: PathBuf,
    start_pts_us: i64,
    bytes_in_seg: u64,
}

pub struct Pipeline {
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

    unsafe fn build(cfg: Config) -> Result<Pipeline, String> {
        let sw = sw_format(cfg.drm_fourcc)?;
        let node = CString::new(cfg.render_node.clone()).unwrap();

        let mut drm_dev = null_mut();
        check(
            ff::av_hwdevice_ctx_create(&mut drm_dev, ff::AVHWDeviceType::AV_HWDEVICE_TYPE_DRM, node.as_ptr(), null_mut(), 0),
            "open DRM device",
        )?;
        let drm_frames = ff::av_hwframe_ctx_alloc(drm_dev);
        if drm_frames.is_null() {
            return Err("av_hwframe_ctx_alloc failed".into());
        }
        let fc = (*drm_frames).data as *mut ff::AVHWFramesContext;
        (*fc).format = Pix::AV_PIX_FMT_DRM_PRIME;
        (*fc).sw_format = sw;
        (*fc).width = cfg.width;
        (*fc).height = cfg.height;
        check(ff::av_hwframe_ctx_init(drm_frames), "init DRM frames ctx")?;

        // ---- filter graph: drm_prime -> vaapi -> nv12
        let graph = ff::avfilter_graph_alloc();
        let buffer = ff::avfilter_get_by_name(c"buffer".as_ptr());
        let src = ff::avfilter_graph_alloc_filter(graph, buffer, c"in".as_ptr());
        let params = ff::av_buffersrc_parameters_alloc();
        (*params).format = Pix::AV_PIX_FMT_DRM_PRIME as i32;
        (*params).width = cfg.width;
        (*params).height = cfg.height;
        (*params).time_base = ff::AVRational { num: 1, den: 1_000_000 };
        (*params).frame_rate = ff::AVRational { num: cfg.fps, den: 1 };
        (*params).hw_frames_ctx = drm_frames;
        check(ff::av_buffersrc_parameters_set(src, params), "buffersrc params")?;
        ff::av_free(params as *mut c_void);
        check(ff::avfilter_init_str(src, null()), "init buffersrc")?;

        let mut sink = null_mut();
        check(
            ff::avfilter_graph_create_filter(
                &mut sink,
                ff::avfilter_get_by_name(c"buffersink".as_ptr()),
                c"out".as_ptr(),
                null(),
                null_mut(),
                graph,
            ),
            "create buffersink",
        )?;

        let mut outputs = ff::avfilter_inout_alloc();
        let mut inputs = ff::avfilter_inout_alloc();
        (*outputs).name = ff::av_strdup(c"in".as_ptr());
        (*outputs).filter_ctx = src;
        (*outputs).pad_idx = 0;
        (*outputs).next = null_mut();
        (*inputs).name = ff::av_strdup(c"out".as_ptr());
        (*inputs).filter_ctx = sink;
        (*inputs).pad_idx = 0;
        (*inputs).next = null_mut();
        let desc = c"hwmap=derive_device=vaapi,scale_vaapi=format=nv12";
        check(ff::avfilter_graph_parse_ptr(graph, desc.as_ptr(), &mut inputs, &mut outputs, null_mut()), "parse filter graph")?;
        ff::avfilter_inout_free(&mut inputs);
        ff::avfilter_inout_free(&mut outputs);
        check(ff::avfilter_graph_config(graph, null_mut()), "configure filter graph")?;

        // ---- encoder
        let name = CString::new(cfg.encoder.clone()).unwrap();
        let codec = ff::avcodec_find_encoder_by_name(name.as_ptr());
        if codec.is_null() {
            return Err(format!("encoder {} not available in this ffmpeg", cfg.encoder));
        }
        let enc = ff::avcodec_alloc_context3(codec);
        (*enc).width = cfg.width;
        (*enc).height = cfg.height;
        (*enc).pix_fmt = Pix::AV_PIX_FMT_VAAPI;
        (*enc).time_base = ff::AVRational { num: 1, den: 1_000_000 };
        (*enc).framerate = ff::AVRational { num: cfg.fps, den: 1 };
        (*enc).bit_rate = cfg.bitrate_bps;
        (*enc).rc_max_rate = cfg.bitrate_bps;
        (*enc).rc_buffer_size = cfg.bitrate_bps as i32;
        (*enc).gop_size = 100_000; // keyframes are forced at segment boundaries
        (*enc).max_b_frames = 0;
        let sink_frames = ff::av_buffersink_get_hw_frames_ctx(sink);
        if sink_frames.is_null() {
            return Err("filter graph produced no VAAPI frames context".into());
        }
        (*enc).hw_frames_ctx = ff::av_buffer_ref(sink_frames);
        check(ff::avcodec_open2(enc, codec, null_mut()), "open encoder")?;

        let seg = Segmenter {
            seq: cfg.ring.list().last().map(|s| s.seq + 2).unwrap_or(1), // +2 leaves a gap after a restart
            ring: Ring::new(cfg.ring.dir.clone(), cfg.ring.seg_secs),
            oc: null_mut(),
            part: PathBuf::new(),
            done: PathBuf::new(),
            start_pts_us: 0,
            bytes_in_seg: 0,
        };
        Ok(Pipeline {
            cfg,
            drm_dev,
            drm_frames,
            graph,
            src,
            sink,
            enc,
            pkt: ff::av_packet_alloc(),
            filt: ff::av_frame_alloc(),
            last: null_mut(),
            seg,
            want_key: true,
            last_encode_pts_us: i64::MIN,
            counters: Counters::default(),
        })
    }

    /// Feed one DMA-BUF frame (fd is duplicated; caller may requeue the PipeWire buffer).
    pub fn push_dmabuf(&mut self, fd: RawFd, stride: i32, offset: i32, modifier: u64, pts_us: i64) -> Result<(), String> {
        unsafe {
            let dup = BorrowedFd::borrow_raw(fd).try_clone_to_owned().map_err(|e| format!("dup fd: {e}"))?;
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

            let f = ff::av_frame_alloc();
            (*f).format = Pix::AV_PIX_FMT_DRM_PRIME as i32;
            (*f).width = self.cfg.width;
            (*f).height = self.cfg.height;
            (*f).pts = pts_us;
            (*f).data[0] = desc_ptr as *mut u8;
            (*f).buf[0] = ff::av_buffer_create(
                desc_ptr as *mut u8,
                std::mem::size_of::<ff::AVDRMFrameDescriptor>(),
                Some(free_drm_desc),
                null_mut(),
                0,
            );
            (*f).hw_frames_ctx = ff::av_buffer_ref(self.drm_frames);
            let r = ff::av_buffersrc_add_frame_flags(self.src, f, 0);
            let mut f = f;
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
    /// segments keep closing (no GPU work besides a skip-frame encode).
    pub fn heartbeat(&mut self, now_us: i64, min_gap_us: i64) -> Result<(), String> {
        if self.last.is_null() || now_us - self.last_encode_pts_us < min_gap_us {
            return Ok(());
        }
        unsafe {
            let f = ff::av_frame_clone(self.last);
            (*f).pts = now_us;
            let r = self.encode(f, now_us);
            let mut f = f;
            ff::av_frame_free(&mut f);
            self.counters.heartbeat_frames += 1;
            r
        }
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
        let _ = std::fs::rename(&self.seg.part, &self.seg.done);
        self.seg.seq += 1;
        self.counters.segments += 1;
        self.seg.ring.prune(self.cfg.window_secs);
    }

    unsafe fn roll_segment(&mut self, pkt_pts_us: i64) -> Result<(), String> {
        self.close_segment();
        blaze_core::ring::ensure_private_dir(&self.seg.ring.dir).map_err(|e| e.to_string())?;
        self.seg.done = self.seg.ring.dir.join(format!("seg_{:010}.ts", self.seg.seq));
        self.seg.part = self.seg.ring.dir.join(format!("seg_{:010}.ts.part", self.seg.seq));
        let path = CString::new(self.seg.part.to_string_lossy().as_bytes()).unwrap();
        let mut oc = null_mut();
        check(
            ff::avformat_alloc_output_context2(&mut oc, null(), c"mpegts".as_ptr(), path.as_ptr()),
            "alloc mpegts muxer",
        )?;
        let st = ff::avformat_new_stream(oc, null());
        check(ff::avcodec_parameters_from_context((*st).codecpar, self.enc), "copy codec params")?;
        (*st).time_base = ff::AVRational { num: 1, den: 90_000 };
        check(ff::avio_open(&mut (*oc).pb, path.as_ptr(), ff::AVIO_FLAG_WRITE as i32), "open segment file")?;
        check(ff::avformat_write_header(oc, null_mut()), "write segment header")?;
        self.seg.oc = oc;
        self.seg.start_pts_us = pkt_pts_us;
        self.seg.bytes_in_seg = 0;
        Ok(())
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
