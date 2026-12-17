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
- **Audio tracks:** Captures game/desktop audio (default sink monitor) and optional microphone (off by default for privacy) as separate 48 kHz AAC tracks synchronized on a single clock.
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

## License

Apache-2.0
