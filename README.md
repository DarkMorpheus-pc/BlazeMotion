# Blaze Motion (Rust core)

Lightweight game clip recorder core for SolarUI / Niri. Zero polling: everything is event driven.

| Crate | Role |
|---|---|
| `blaze-core` | category inference, game detection, session state machine, config/hotkeys, IPC protocol |
| `blaze-motiond` | daemon: Niri IPC event stream + Unix socket (`$XDG_RUNTIME_DIR/blaze-motion.sock`) |
| `blazectl` | CLI used by Niri keybinds and the UI shell |

## Hotkeys (work in games and on the desktop)
`blazectl install-binds` writes `~/.config/niri/blaze-motion.kdl` from `config.toml` hotkeys; add
`include "blaze-motion.kdl"` to niri's `config.kdl` once. Binds use `allow-inhibiting=false`, so they fire inside
fullscreen games. If the app/daemon is not running, a bind exits silently (code 3).

## Game detection
Niri `app_id` (`steam_app_<id>`, gamescope, user `[[games]]` profiles), then a one-time `/proc` look
(`SteamAppId`, `LUTRIS_GAME_NAME`, `steamapps/common`) when a window opens. Browsers/terminals are rejected early.

## Post-game trends sync
While a game runs the daemon only queues `pending_sync` (persisted in `$XDG_STATE_HOME/blaze-motion/state.json`).
On exit it emits `game_exited {category}`; the UI refreshes Steam trends then calls `ack-sync`
(refused while a game is running).

## Status
Done: detection, session logic, hotkey binds, IPC, config. **Not yet implemented:** capture/replay buffer
(`save-clip` returns an explicit error), UI shell (Tauri), audio, export.

## GPU selection (auto, overridable)
`blazectl gpus` enumerates GPUs from sysfs, test-encodes with ffmpeg (once; dGPU is skipped on battery so it is
never woken), and prints the automatic choice. Policy: GPU that drives the display (zero-copy) > integrated on battery
> discrete on AC; software only as last resort. Override in `config.toml`:
```toml
[gpu]
mode = "manual"          # or "auto"
device = "0000:01:00.0"  # PCI slot from `blazectl gpus`
codec = "h264"           # auto | hevc | h264 | av1
```

## Replay buffer modes
`buffer_mode = "always" | "in-game" | "on-demand"` in config.toml. `status` reports `buffer_wanted`; in `on-demand`
mode use `blazectl buffer on|off`.

## Capture spike findings (Niri 26.04)
- Niri exposes `org.gnome.Mutter.ScreenCast` on the session bus: sessions start **without a consent dialog**
  (`spikes/screencast_spike.py` got a PipeWire node). The daemon will use it directly via zbus; no portal/restore token.
- The stream is **DMA-BUF only**: `pipewiresrc ! video/x-raw` (SHM) fails with "no more input formats".
- Generic GL download path (`glupload ! glcolorconvert ! gldownload`) negotiated but delivered no frames and used
  ~355 MB RSS: rejected. Intended path is VA (`vapostproc ! vah265enc`) which needs the freeworld GStreamer VA plugin.

## Update after installing RPM Fusion drivers (dev machine)
- `intel-media-driver` (nonfree): Intel now encodes (VAAPI + QSV, HEVC/H.264). `blazectl gpus` auto-selects the Intel iGPU:
  `drives the display (zero-copy capture)`.
- `gstreamer1-plugins-bad-freeworld` does **not** ship VA encoders (only x265/de265/svt-hevc). Fedora's GStreamer `va` plugin has no
  `vah264enc/vah265enc/vapostproc`, so the planned GStreamer-VA capture path is not available on Fedora-based BlazeOS as is.
- Decision pending: (A) BlazeOS rebuilds gst-plugins-bad with VA encoders, or (B) Rust helper `blaze-capture` using
  pipewire-rs (DMA-BUF) + libav (DRM_PRIME -> VAAPI/QSV/NVENC), reusing the ffmpeg encoder names already probed by `gpu.rs`.

## blaze-capture (DMA-BUF -> GPU encode -> ring) — working prototype
`blaze-capture --node <pw node> [--ring DIR] [--seg 2] [--window 30] [--encoder hevc_vaapi] [--render /dev/dri/renderD128]`
- PipeWire (pipewire-rs) negotiates **DMA-BUF, LINEAR modifier** (BGRx/BGRA/RGBx/RGBA) with Niri's screencast node.
- libav (ffmpeg-sys-next): `DRM_PRIME -> hwmap(vaapi) -> scale_vaapi(nv12) -> hevc_vaapi -> mpegts`, no CPU pixel copies.
- Forced IDR at each segment boundary; segments are `seg_<seq>.ts` (see `blaze_core::ring`). Idle screens get a 4 Hz
  heartbeat re-encode so segments keep closing.
- Verified on this machine: 1080p60 -> 1.2 MB decoded PNG of the real desktop (decoded with NVDEC via GStreamer).
- Packaging note: `ffmpeg-free` has **no H.264/HEVC decoders**; BlazeOS must ship full ffmpeg (RPM Fusion) for editor
  previews, thumbnails and export.

## Roadmap order (decided)
1. Performance gate (done): leak-free FFI paths, nice(10) helper, `spikes/bench_fps.py` A/B/A FPS benchmark.
2. Audio (done): game (default-sink monitor) + optional mic as separate AAC tracks, A/V on one clock.
3. Daemon API for the UI: clip library listing, settings read/apply (config.toml write), GPU info, live events.
4. UI shell (Tauri) wired to that API.
5. NVENC / cross-GPU fallback, per-app audio buses (virtual sinks), RNNoise.

## Measurements (this laptop: Intel UHD display GPU encodes, vkcube 1080p on the NVIDIA GPU, ~610 fps synthetic)
| | avg FPS | 1% low | p99 frametime |
|---|---|---|---|
| baseline A / C | 612.8 / 611.7 | 510 / 498 | 1.96 / 2.01 ms |
| recording (helper `nice 10`) | 611.3 (-0.2%) | 445 (-11.7%) | 2.25 ms (+0.27 ms) |
Helper memory: RSS 123 MB = 65 MB anonymous + 57 MB file-backed (shared libs/driver, shared with other processes).
Real-game numbers still needed (use MangoHud on a real title).
