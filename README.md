# Blaze Motion

**Capture the moment with Blaze!**

Lightweight, zero-polling Rust game clip recorder and desktop studio built for **BlazeOS (SolarUI / Niri)** on Wayland, PipeWire, and hardware video encoders.

## Architecture

| Component | Role | Runtime Footprint |
|---|---|---|
| `crates/blaze-core` | Game detection, category inference, session state machine, GPU auto-selection policy, private segment ring, clip store, `config.toml` & Niri KDL generator, PipeWire node discovery, ffmpeg exporter | Pure Rust library |
| `crates/blaze-motiond` | Event-driven background daemon: Niri IPC `EventStream`, pure-Rust `zbus` ScreenCast client, lock-free capture supervisor, Unix socket JSON-RPC (`$XDG_RUNTIME_DIR/blaze-motion.sock`) | ~3 MB RSS, 0% idle CPU |
| `crates/blaze-capture` | Isolated capture helper (`pipewire-rs` DMA-BUF + `libav` VA-API HEVC/H.264 + AAC audio tracks) writing closed-GOP MPEG-TS segments to a private `0700` tmpfs ring | ~4–5% of 1 core, ~65 MB private anon RAM |
| `crates/blazectl` | Fast CLI invoked by Niri global keybinds (`allow-inhibiting=false`) and scripts | ~686 KB binary |
| `crates/blaze-ui` | Native Tauri 2 desktop application (`blaze-motion`) embedding the React studio (`ui/dist`) with zero Node.js runtime dependency | Native WebKitGTK window |

## Key Features

- **Zero-copy Wayland capture:** Uses Niri's `org.gnome.Mutter.ScreenCast` over D-Bus without consent dialogs; DMA-BUF frames stay on the display GPU (`DRM_PRIME -> hwmap(vaapi) -> scale_vaapi(nv12) -> hevc_vaapi`).
- **Automatic dual-GPU selection:** Enumerates GPUs via `sysfs` and verifies real encoder capabilities (preferring the display-driving GPU for zero-copy, never waking a sleeping dGPU on battery), with full manual override in `config.toml` or the UI.
- **Instant F8 retroactive clips everywhere:** Works in fullscreen games and on the desktop (`buffer_mode = "always" | "in-game" | "on-demand"`). Saving a clip concatenates closed-GOP ring segments and remuxes with `ffmpeg -c copy` (no re-encode).
- **Zero-FPS-drop policy:** All background Steam trend recommendations, GPU re-probes, and ffmpeg exports are strictly locked while a game window is open. When the game closes, Blaze Motion automatically refreshes recommendations for the detected game category.
- **Audio mixing & optional multitrack (`0.1.0-5`):** Captures desktop/game audio (selected or default PipeWire sink monitor) and optional microphone (`capture_mic`, off by default for privacy) with independent `0–200%` gain controls and monotonic PTS silence-fill so idle voice mics never drop out. By default (`separate_tracks = false`), desktop and microphone audio are mixed into a single `48 kHz` AAC stream (`amix`) for immediate playback in Discord, VLC, and browsers; enabling `separate_tracks = true` preserves discrete multi-track AAC streams (`-map`) for NLE editing.
- **Screen & resource lifecycle controls (`0.1.0-4`–`0.1.0-5`):** Includes DRM monitor output selection, hardware VA-API output resolution scaling, mouse cursor visibility toggle, synthesized clip confirmation chime, and `stop_on_window_close = true` by default (closing the desktop window cleanly stops both `blaze-capture` and `blaze-motiond` so zero background capture processes remain running unless explicitly disabled).
- **Security by default:** Private `0700` ring directory under `$XDG_RUNTIME_DIR`, `0600` segments/clips/config/socket, `O_NOFOLLOW` symlink protection, strict clip ID validation, and 4 GiB tmpfs ring RAM safety cap.

## Quick Build & Local System Install

```bash
# 1. Build the React frontend bundle
cd ui && npm install --legacy-peer-deps && npm run build && cd ..

# 2. Build all Rust release binaries (daemon, capture helper, CLI, desktop app)
cargo build --release

# 3. Install binaries, .desktop launcher, icon, systemd user service, and Niri binds
./packaging/install-local.sh
```

Add one line to `~/.config/niri/config.kdl` to enable global hotkeys (`F8`, `Shift+F8`, `F10`):

```kdl
include "blaze-motion.kdl"
```

## Development Mode (Browser)

```bash
./target/release/blaze-motiond &
cd ui && npm run dev
```

## Verification & Known Limitations

Run automated backend unit/integration tests and frontend typecheck/bundle verification:

```bash
cargo test --workspace
cd ui && npm run build
```

### Known Architectural Scope (`0.1.0-5`)
- **Compositor Scope:** Automatic ScreenCast stream negotiation targets Niri's `org.gnome.Mutter.ScreenCast` D-Bus interface on Wayland (primary platform: BlazeOS SolarUI / Fedora 45).
- **Hardware Encoder Scope (VA-API):** Zero-copy `DRM_PRIME -> VA-API` encoding (`hevc_vaapi` / `h264_vaapi`) requires a working Linux VA-API driver (Intel `iHD` / AMD `radeonsi` Mesa VA-API). Proprietary NVIDIA drivers without a VA-API encode backend and cross-GPU Prime capture (`dGPU -> iGPU`) are not yet implemented.
- **Idle Overhead Measurement:** In the default `buffer_mode = "in-game"` mode, `blaze-capture` is not spawned on the desktop (`blaze-motiond` idles on Niri IPC socket events at ~3 MiB RSS). When `stop_on_window_close = true` (default), closing the studio window terminates both processes completely.

## License

Apache-2.0
