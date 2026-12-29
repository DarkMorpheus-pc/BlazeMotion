//! GPU topology discovery (sysfs) and automatic encoder-GPU selection.
//!
//! Goal: on any BlazeOS machine (desktop, laptop, hybrid, single GPU) pick the
//! GPU whose media engine records with the least impact on the game, while the
//! user can always override it manually.
//!
//! Policy rationale
//! * The composited frame (game + desktop) already lives on the GPU that drives
//!   the display. Encoding there keeps the PipeWire DMA-BUF zero-copy; encoding
//!   on another GPU forces a copy through system RAM (~190 MB/s at 1080p60 NV12).
//! * Media engines (NVENC / Intel QSV / AMD VCN) are separate silicon from the
//!   3D engine, so encoding on the display GPU does not steal shader time.
//! * On battery, never wake a sleeping discrete GPU just to record.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Intel,
    Amd,
    Nvidia,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuKind {
    Integrated,
    Discrete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gpu {
    /// PCI slot, e.g. `0000:01:00.0` (stable across reboots, used in config).
    pub id: String,
    pub vendor: Vendor,
    pub kind: GpuKind,
    pub driver: String,
    /// e.g. `/dev/dri/renderD128`
    pub render_node: Option<String>,
    /// At least one connected connector is on this GPU.
    pub drives_display: bool,
    pub boot_vga: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Hevc,
    H264,
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Vaapi,
    Nvenc,
    Qsv,
    Vulkan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cap {
    pub backend: Backend,
    pub codec: Codec,
}

impl Cap {
    pub fn ffmpeg_encoder(self) -> &'static str {
        match (self.backend, self.codec) {
            (Backend::Vaapi, Codec::Hevc) => "hevc_vaapi",
            (Backend::Vaapi, Codec::H264) => "h264_vaapi",
            (Backend::Vaapi, Codec::Av1) => "av1_vaapi",
            (Backend::Nvenc, Codec::Hevc) => "hevc_nvenc",
            (Backend::Nvenc, Codec::H264) => "h264_nvenc",
            (Backend::Nvenc, Codec::Av1) => "av1_nvenc",
            (Backend::Qsv, Codec::Hevc) => "hevc_qsv",
            (Backend::Qsv, Codec::H264) => "h264_qsv",
            (Backend::Qsv, Codec::Av1) => "av1_qsv",
            (Backend::Vulkan, Codec::Hevc) => "hevc_vulkan",
            (Backend::Vulkan, Codec::H264) => "h264_vulkan",
            (Backend::Vulkan, Codec::Av1) => "av1_vulkan",
        }
    }
}

/// Backends worth probing for a vendor, best first.
pub fn backends_for(vendor: Vendor) -> &'static [Backend] {
    match vendor {
        Vendor::Nvidia => &[Backend::Nvenc],
        Vendor::Intel => &[Backend::Vaapi, Backend::Qsv],
        Vendor::Amd => &[Backend::Vaapi],
        Vendor::Other => &[Backend::Vaapi],
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub gpu: Gpu,
    pub caps: Vec<Cap>,
    /// false = never tested (e.g. dGPU skipped on battery); not eligible.
    pub probed: bool,
}

// ---------------------------------------------------------------- sysfs

fn read_trim(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn hex(p: &Path) -> Option<u32> {
    u32::from_str_radix(read_trim(p)?.trim_start_matches("0x"), 16).ok()
}

/// Enumerate GPUs. `root` is `/sys` (injectable for tests).
pub fn enumerate(root: &Path) -> Vec<Gpu> {
    let drm = root.join("class/drm");
    let Ok(rd) = fs::read_dir(&drm) else { return Vec::new() };
    let mut cards: Vec<String> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit()))
        .collect();
    cards.sort();

    let mut gpus = Vec::new();
    for card in cards {
        let dev = drm.join(&card).join("device");
        let Ok(real) = fs::canonicalize(&dev) else { continue };
        let Some(vendor_id) = hex(&dev.join("vendor")) else { continue };
        let id = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Only PCI GPUs (skip virtual/platform display devices).
        if id.matches(':').count() < 2 {
            continue;
        }
        let vendor = match vendor_id {
            0x8086 => Vendor::Intel,
            0x1002 => Vendor::Amd,
            0x10de => Vendor::Nvidia,
            _ => Vendor::Other,
        };
        let driver = fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let render_node = fs::read_dir(dev.join("drm"))
            .ok()
            .and_then(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .find(|n| n.starts_with("renderD"))
            })
            .map(|n| format!("/dev/dri/{n}"));
        let drives_display = fs::read_dir(&drm)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(&format!("{card}-")))
            .any(|n| read_trim(&drm.join(&n).join("status")).as_deref() == Some("connected"));
        let vram = read_trim(&dev.join("mem_info_vram_total")).and_then(|s| s.parse::<u64>().ok());
        let boot_vga = read_trim(&dev.join("boot_vga")).as_deref() == Some("1");
        // PCI depth: iGPUs hang directly off the root complex.
        let depth = real
            .components()
            .filter(|c| c.as_os_str().to_string_lossy().matches(':').count() == 2)
            .count();
        let kind = match vendor {
            Vendor::Nvidia => GpuKind::Discrete,
            Vendor::Intel if depth <= 1 => GpuKind::Integrated,
            Vendor::Intel => GpuKind::Discrete, // Arc
            Vendor::Amd => match vram {
                Some(v) if v >= 3 << 30 => GpuKind::Discrete,
                _ => GpuKind::Integrated,
            },
            Vendor::Other => {
                if depth <= 1 { GpuKind::Integrated } else { GpuKind::Discrete }
            }
        };
        gpus.push(Gpu { id, vendor, kind, driver, render_node, drives_display, boot_vga });
    }
    gpus
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayOutput {
    pub connector: String,
    pub gpu_id: String,
    pub resolution: Option<String>,
}

/// `(gpu_id, connector)` for every connected output, e.g. `("0000:00:02.0", "eDP-1")`.
/// Niri output names are the DRM connector names.
pub fn connected_connectors(root: &Path) -> Vec<(String, String)> {
    enumerate_displays(root)
        .into_iter()
        .map(|d| (d.gpu_id, d.connector))
        .collect()
}

/// Discover every connected DRM display with its owning GPU PCI slot and preferred/native mode.
pub fn enumerate_displays(root: &Path) -> Vec<DisplayOutput> {
    let drm = root.join("class/drm");
    let Ok(rd) = fs::read_dir(&drm) else { return Vec::new() };
    let mut out = Vec::new();
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for n in names {
        let Some((card, conn)) = n.split_once('-') else { continue };
        if !card.starts_with("card") || read_trim(&drm.join(&n).join("status")).as_deref() != Some("connected") {
            continue;
        }
        let Ok(real) = fs::canonicalize(drm.join(card).join("device")) else { continue };
        let Some(id) = real.file_name() else { continue };
        let resolution = fs::read_to_string(drm.join(&n).join("modes"))
            .ok()
            .and_then(|s| s.lines().next().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned));
        out.push(DisplayOutput {
            connector: conn.to_string(),
            gpu_id: id.to_string_lossy().into_owned(),
            resolution,
        });
    }
    out
}

/// Laptop detection: DMI chassis type (8,9,10,11,14,30,31,32) or a battery.
pub fn is_laptop(root: &Path) -> bool {
    let chassis = read_trim(&root.join("class/dmi/id/chassis_type")).and_then(|s| s.parse::<u32>().ok());
    if matches!(chassis, Some(8 | 9 | 10 | 11 | 14 | 30 | 31 | 32)) {
        return true;
    }
    power_supplies(root).iter().any(|(_, kind, _)| kind == "Battery")
}

/// (name, type, status)
fn power_supplies(root: &Path) -> Vec<(String, String, String)> {
    let Ok(rd) = fs::read_dir(root.join("class/power_supply")) else { return Vec::new() };
    rd.filter_map(|e| e.ok())
        .map(|e| {
            let p = e.path();
            (
                e.file_name().to_string_lossy().into_owned(),
                read_trim(&p.join("type")).unwrap_or_default(),
                read_trim(&p.join("status")).unwrap_or_default(),
            )
        })
        .collect()
}

/// True when running on battery (any mains supply online => false).
pub fn on_battery(root: &Path) -> bool {
    let ps = power_supplies(root);
    let has_bat = ps.iter().any(|(_, t, _)| t == "Battery");
    if !has_bat {
        return false;
    }
    let mains_online = ps.iter().any(|(n, t, _)| {
        t == "Mains" && read_trim(&root.join("class/power_supply").join(n).join("online")).as_deref() == Some("1")
    });
    !mains_online
}

pub fn context(root: &Path) -> Context {
    Context { laptop: is_laptop(root), on_battery: on_battery(root) }
}

// --------------------------------------------------------------- policy

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub laptop: bool,
    pub on_battery: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuMode {
    #[default]
    Auto,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodecPref {
    #[default]
    Auto,
    Hevc,
    H264,
    Av1,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuConfig {
    pub mode: GpuMode,
    /// PCI slot of the GPU to use when `mode = "manual"`.
    pub device: Option<String>,
    pub codec: CodecPref,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    /// None = software fallback (CPU encode, will cost FPS; UI must warn).
    pub gpu_id: Option<String>,
    pub cap: Option<Cap>,
    pub zero_copy: bool,
    pub reason: String,
}

fn codec_order(pref: CodecPref) -> Vec<Codec> {
    match pref {
        CodecPref::Auto => vec![Codec::Hevc, Codec::H264, Codec::Av1],
        CodecPref::Hevc => vec![Codec::Hevc, Codec::H264, Codec::Av1],
        CodecPref::H264 => vec![Codec::H264, Codec::Hevc, Codec::Av1],
        CodecPref::Av1 => vec![Codec::Av1, Codec::Hevc, Codec::H264],
    }
}

fn pick_cap(c: &Candidate, codecs: &[Codec]) -> Option<Cap> {
    let backend_rank = |b: Backend| backends_for(c.gpu.vendor).iter().position(|x| *x == b).unwrap_or(99);
    codecs.iter().find_map(|codec| {
        c.caps
            .iter()
            .filter(|cap| cap.codec == *codec)
            .min_by_key(|cap| backend_rank(cap.backend))
            .copied()
    })
}

fn score(c: &Candidate, ctx: &Context) -> i32 {
    let mut s = 0;
    if c.gpu.drives_display {
        s += 100; // zero-copy DMA-BUF path
    }
    if ctx.laptop && ctx.on_battery {
        if c.gpu.kind == GpuKind::Integrated {
            s += 60; // don't wake the dGPU
        }
    } else if c.gpu.kind == GpuKind::Discrete {
        s += 20; // strongest media engine when copy is unavoidable
    }
    if c.gpu.boot_vga {
        s += 1;
    }
    s
}

pub fn select(cands: &[Candidate], ctx: &Context, cfg: &GpuConfig) -> Selection {
    let codecs = codec_order(cfg.codec);
    let eligible: Vec<&Candidate> = cands.iter().filter(|c| !c.caps.is_empty()).collect();
    let mut note = String::new();

    if cfg.mode == GpuMode::Manual {
        match cfg.device.as_deref().and_then(|d| cands.iter().find(|c| c.gpu.id == d)) {
            Some(c) => {
                if let Some(cap) = pick_cap(c, &codecs) {
                    return Selection {
                        gpu_id: Some(c.gpu.id.clone()),
                        cap: Some(cap),
                        zero_copy: c.gpu.drives_display,
                        reason: "manual selection".into(),
                    };
                }
                note = format!("manual GPU {} has no working encoder; ", c.gpu.id);
            }
            None => note = "manual GPU not found; ".into(),
        }
    }

    let best = eligible.iter().max_by_key(|c| score(c, ctx));
    if let Some(c) = best {
        if let Some(cap) = pick_cap(c, &codecs) {
            let why = if c.gpu.drives_display {
                "drives the display (zero-copy capture)"
            } else if ctx.laptop && ctx.on_battery && c.gpu.kind == GpuKind::Integrated {
                "integrated GPU on battery (dGPU stays asleep)"
            } else if c.gpu.kind == GpuKind::Discrete {
                "strongest available media engine"
            } else {
                "only capable GPU"
            };
            return Selection {
                gpu_id: Some(c.gpu.id.clone()),
                cap: Some(cap),
                zero_copy: c.gpu.drives_display,
                reason: format!("{note}auto: {why}"),
            };
        }
    }
    Selection {
        gpu_id: None,
        cap: None,
        zero_copy: false,
        reason: format!("{note}no hardware encoder found; software fallback (higher CPU/FPS cost)"),
    }
}

// ---------------------------------------------------------------- probe

/// Runs an external command and reports success; injectable for tests.
pub trait Runner {
    fn run(&self, program: &str, args: &[String]) -> bool;
    fn output(&self, program: &str, args: &[String]) -> Option<String>;
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, program: &str, args: &[String]) -> bool {
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    fn output(&self, program: &str, args: &[String]) -> Option<String> {
        let o = std::process::Command::new(program).args(args).stdin(std::process::Stdio::null()).output().ok()?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// CUDA/NVENC index of a PCI slot via nvidia-smi (falls back to 0).
pub fn nvidia_index(r: &dyn Runner, pci_id: &str) -> u32 {
    let Some(out) = r.output("nvidia-smi", &s(&["--query-gpu=index,pci.bus_id", "--format=csv,noheader"])) else {
        return 0;
    };
    // smi prints 00000000:01:00.0, sysfs 0000:01:00.0 -> compare bus:dev.fn
    let want = pci_id.splitn(2, ':').nth(1).unwrap_or(pci_id).to_lowercase();
    for line in out.lines() {
        let mut it = line.split(',');
        let (Some(idx), Some(bus)) = (it.next(), it.next()) else { continue };
        if bus.trim().to_lowercase().ends_with(&want) {
            return idx.trim().parse().unwrap_or(0);
        }
    }
    0
}

fn probe_args(gpu: &Gpu, cap: Cap, nv_index: u32) -> Option<Vec<String>> {
    let src = ["-v", "error", "-f", "lavfi", "-i", "color=black:s=1280x720:r=30", "-frames:v", "5"];
    let mut a: Vec<String> = s(&src);
    match cap.backend {
        Backend::Vaapi => {
            let node = gpu.render_node.as_ref()?;
            a.extend(s(&["-init_hw_device"]));
            a.push(format!("vaapi=va:{node}"));
            a.extend(s(&["-filter_hw_device", "va", "-vf", "format=nv12,hwupload", "-c:v"]));
        }
        Backend::Nvenc => {
            a.extend(s(&["-pix_fmt", "yuv420p", "-gpu"]));
            a.push(nv_index_str(nv_index));
            a.push("-c:v".into());
        }
        Backend::Qsv => {
            let node = gpu.render_node.as_ref()?;
            a.extend(s(&["-init_hw_device"]));
            a.push(format!("qsv=qs:hw,child_device={node}"));
            a.extend(s(&["-filter_hw_device", "qs", "-vf", "format=nv12,hwupload=extra_hw_frames=16", "-c:v"]));
        }
        Backend::Vulkan => return None, // not used for recording yet
    }
    a.push(cap.ffmpeg_encoder().into());
    a.extend(s(&["-f", "null", "-"]));
    Some(a)
}

fn nv_index_str(i: u32) -> String {
    i.to_string()
}

/// Test-encode every backend/codec the GPU might support. Slow (spawns ffmpeg);
/// run at first start / hardware change, never while gaming.
pub fn probe_gpu(r: &dyn Runner, gpu: &Gpu) -> Vec<Cap> {
    let nv = if gpu.vendor == Vendor::Nvidia { nvidia_index(r, &gpu.id) } else { 0 };
    let mut caps = Vec::new();
    for backend in backends_for(gpu.vendor) {
        for codec in [Codec::Hevc, Codec::H264, Codec::Av1] {
            let cap = Cap { backend: *backend, codec };
            if let Some(args) = probe_args(gpu, cap, nv) {
                if r.run("ffmpeg", &args) {
                    caps.push(cap);
                }
            }
        }
    }
    caps
}

/// Build candidates. dGPUs are skipped (unprobed) on battery unless `force`.
pub fn probe_all(r: &dyn Runner, gpus: Vec<Gpu>, ctx: &Context, force: bool) -> Vec<Candidate> {
    gpus.into_iter()
        .map(|gpu| {
            let skip = ctx.laptop && ctx.on_battery && gpu.kind == GpuKind::Discrete && !gpu.drives_display && !force;
            if skip {
                Candidate { gpu, caps: Vec::new(), probed: false }
            } else {
                let caps = probe_gpu(r, &gpu);
                Candidate { gpu, caps, probed: true }
            }
        })
        .collect()
}

pub fn sysfs_root() -> PathBuf {
    PathBuf::from("/sys")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn gpu(id: &str, vendor: Vendor, kind: GpuKind, display: bool) -> Gpu {
        Gpu {
            id: id.into(),
            vendor,
            kind,
            driver: "x".into(),
            render_node: Some(format!("/dev/dri/render-{id}")),
            drives_display: display,
            boot_vga: display,
        }
    }
    fn cand(g: Gpu, caps: &[(Backend, Codec)]) -> Candidate {
        let probed = true;
        Candidate { gpu: g, caps: caps.iter().map(|(b, c)| Cap { backend: *b, codec: *c }).collect(), probed }
    }
    const AC: Context = Context { laptop: true, on_battery: false };
    const BAT: Context = Context { laptop: true, on_battery: true };
    const DESK: Context = Context { laptop: false, on_battery: false };
    use Backend::*;
    use Codec::*;

    fn hybrid() -> Vec<Candidate> {
        vec![
            cand(gpu("0000:00:02.0", Vendor::Intel, GpuKind::Integrated, true), &[(Vaapi, Hevc), (Vaapi, H264)]),
            cand(gpu("0000:01:00.0", Vendor::Nvidia, GpuKind::Discrete, false), &[(Nvenc, Hevc), (Nvenc, H264), (Nvenc, Av1)]),
        ]
    }

    #[test]
    fn hybrid_laptop_uses_display_igpu_even_on_ac() {
        let s = select(&hybrid(), &AC, &GpuConfig::default());
        assert_eq!(s.gpu_id.as_deref(), Some("0000:00:02.0"));
        assert_eq!(s.cap, Some(Cap { backend: Vaapi, codec: Hevc }));
        assert!(s.zero_copy);
    }

    #[test]
    fn battery_never_picks_sleeping_dgpu() {
        let mut c = hybrid();
        c[0].caps.clear(); // pretend iGPU cannot encode
        // dGPU would be the only option -> still allowed, but with iGPU capable it never is:
        let s = select(&hybrid(), &BAT, &GpuConfig::default());
        assert_eq!(s.gpu_id.as_deref(), Some("0000:00:02.0"));
    }

    #[test]
    fn desktop_dgpu_drives_display() {
        let c = vec![cand(gpu("0000:01:00.0", Vendor::Nvidia, GpuKind::Discrete, true), &[(Nvenc, Hevc)])];
        let s = select(&c, &DESK, &GpuConfig::default());
        assert_eq!(s.gpu_id.as_deref(), Some("0000:01:00.0"));
        assert!(s.zero_copy);
    }

    #[test]
    fn desktop_display_on_igpu_without_encoder_falls_to_dgpu() {
        let mut c = hybrid();
        c[0].caps.clear();
        let s = select(&c, &DESK, &GpuConfig::default());
        assert_eq!(s.gpu_id.as_deref(), Some("0000:01:00.0"));
        assert!(!s.zero_copy);
    }

    #[test]
    fn manual_override_and_fallback() {
        let cfg = GpuConfig { mode: GpuMode::Manual, device: Some("0000:01:00.0".into()), codec: CodecPref::Av1 };
        let s = select(&hybrid(), &AC, &cfg);
        assert_eq!(s.gpu_id.as_deref(), Some("0000:01:00.0"));
        assert_eq!(s.cap, Some(Cap { backend: Nvenc, codec: Av1 }));
        assert_eq!(s.reason, "manual selection");

        let bad = GpuConfig { mode: GpuMode::Manual, device: Some("9999:99:99.9".into()), codec: CodecPref::Auto };
        let s = select(&hybrid(), &AC, &bad);
        assert_eq!(s.gpu_id.as_deref(), Some("0000:00:02.0"));
        assert!(s.reason.starts_with("manual GPU not found"));
    }

    #[test]
    fn codec_preference_falls_back_within_gpu() {
        let cfg = GpuConfig { codec: CodecPref::Av1, ..Default::default() };
        let s = select(&hybrid(), &AC, &cfg); // iGPU has no AV1 -> HEVC
        assert_eq!(s.cap.unwrap().codec, Hevc);
    }

    #[test]
    fn no_hw_means_software_fallback() {
        let c = vec![cand(gpu("0000:00:02.0", Vendor::Other, GpuKind::Integrated, true), &[])];
        let s = select(&c, &DESK, &GpuConfig::default());
        assert!(s.gpu_id.is_none() && s.cap.is_none());
        assert!(s.reason.contains("software"));
    }

    struct Fake {
        ok: Vec<&'static str>,
        calls: RefCell<Vec<String>>,
    }
    impl Runner for Fake {
        fn run(&self, _p: &str, args: &[String]) -> bool {
            let joined = args.join(" ");
            self.calls.borrow_mut().push(joined.clone());
            self.ok.iter().any(|k| joined.contains(k))
        }
        fn output(&self, _p: &str, _a: &[String]) -> Option<String> {
            Some("0, 00000000:01:00.0\n".into())
        }
    }

    #[test]
    fn probe_detects_caps_and_skips_dgpu_on_battery() {
        let r = Fake { ok: vec!["hevc_vaapi", "h264_vaapi"], calls: RefCell::new(vec![]) };
        let gpus = vec![
            gpu("0000:00:02.0", Vendor::Intel, GpuKind::Integrated, true),
            gpu("0000:01:00.0", Vendor::Nvidia, GpuKind::Discrete, false),
        ];
        let c = probe_all(&r, gpus.clone(), &BAT, false);
        assert_eq!(c[0].caps.len(), 2);
        assert!(!c[1].probed);
        assert!(!r.calls.borrow().iter().any(|c| c.contains("nvenc")), "dGPU must not be woken on battery");
        let c2 = probe_all(&r, gpus, &AC, false);
        assert!(c2[1].probed);
    }

    #[test]
    fn nvidia_index_mapping() {
        let r = Fake { ok: vec![], calls: RefCell::new(vec![]) };
        assert_eq!(nvidia_index(&r, "0000:01:00.0"), 0);
    }

    #[test]
    fn sysfs_enumeration_and_power() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("bm-sysfs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mk = |p: &str| fs::create_dir_all(root.join(p)).unwrap();
        let w = |p: &str, v: &str| fs::write(root.join(p), v).unwrap();
        // devices
        mk("devices/pci0000:00/0000:00:02.0/drm/renderD128");
        mk("devices/pci0000:00/0000:00:01.0/0000:01:00.0/drm/renderD129");
        mk("drivers/i915");
        mk("drivers/nvidia");
        for (dir, vendor, drv) in [
            ("devices/pci0000:00/0000:00:02.0", "0x8086", "i915"),
            ("devices/pci0000:00/0000:00:01.0/0000:01:00.0", "0x10de", "nvidia"),
        ] {
            w(&format!("{dir}/vendor"), vendor);
            symlink(root.join("drivers").join(drv), root.join(dir).join("driver")).unwrap();
        }
        w("devices/pci0000:00/0000:00:02.0/boot_vga", "1\n");
        mk("class/drm/card0-eDP-1");
        w("class/drm/card0-eDP-1/status", "connected\n");
        w("class/drm/card0-eDP-1/modes", "1920x1080\n1280x720\n");
        mk("class/drm/card1-DP-1");
        w("class/drm/card1-DP-1/status", "disconnected\n");
        symlink(root.join("devices/pci0000:00/0000:00:02.0"), {
            mk("class/drm/card0");
            root.join("class/drm/card0/device")
        })
        .unwrap();
        mk("class/drm/card1");
        symlink(root.join("devices/pci0000:00/0000:00:01.0/0000:01:00.0"), root.join("class/drm/card1/device")).unwrap();
        // power
        mk("class/power_supply/BAT0");
        w("class/power_supply/BAT0/type", "Battery\n");
        mk("class/power_supply/AC");
        w("class/power_supply/AC/type", "Mains\n");
        w("class/power_supply/AC/online", "0\n");

        let g = enumerate(&root);
        assert_eq!(connected_connectors(&root), vec![("0000:00:02.0".to_string(), "eDP-1".to_string())]);
        let disp = enumerate_displays(&root);
        assert_eq!(disp.len(), 1);
        assert_eq!(disp[0].connector, "eDP-1");
        assert_eq!(disp[0].gpu_id, "0000:00:02.0");
        assert_eq!(disp[0].resolution.as_deref(), Some("1920x1080"));
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].id, "0000:00:02.0");
        assert_eq!(g[0].kind, GpuKind::Integrated);
        assert!(g[0].drives_display && g[0].boot_vga);
        assert_eq!(g[0].render_node.as_deref(), Some("/dev/dri/renderD128"));
        assert_eq!(g[1].kind, GpuKind::Discrete);
        assert!(!g[1].drives_display);
        assert_eq!(g[1].driver, "nvidia");
        assert!(is_laptop(&root));
        assert!(on_battery(&root));
        w("class/power_supply/AC/online", "1\n");
        assert!(!on_battery(&root));
        let _ = fs::remove_dir_all(&root);
    }
}
