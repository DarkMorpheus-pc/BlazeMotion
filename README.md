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
