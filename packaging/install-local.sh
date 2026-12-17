#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}"

RELEASE_DIR="$ROOT_DIR/target/release"
for bin in blaze-motion blaze-motiond blaze-capture blazectl; do
  if [[ ! -x "$RELEASE_DIR/$bin" ]]; then
    echo "error: missing $RELEASE_DIR/$bin — run 'cargo build --release' first" >&2
    exit 1
  fi
done

mkdir -p "$BIN_DIR" \
  "$DATA_DIR/applications" \
  "$DATA_DIR/icons/hicolor/scalable/apps" \
  "$CONFIG_DIR/systemd/user"

install -m 0755 "$RELEASE_DIR/blaze-motion" "$BIN_DIR/blaze-motion"
install -m 0755 "$RELEASE_DIR/blaze-motiond" "$BIN_DIR/blaze-motiond"
install -m 0755 "$RELEASE_DIR/blaze-capture" "$BIN_DIR/blaze-capture"
install -m 0755 "$RELEASE_DIR/blazectl" "$BIN_DIR/blazectl"

install -m 0644 "$ROOT_DIR/packaging/blaze-motion.svg" \
  "$DATA_DIR/icons/hicolor/scalable/apps/blaze-motion.svg"

# Render .desktop and systemd user unit safely (handles spaces/special chars in BIN_DIR)
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

python3 - "$ROOT_DIR/packaging/blaze-motion.desktop" "$TMP_DIR/blaze-motion.desktop" "$BIN_DIR/blaze-motion" \
  "$ROOT_DIR/packaging/blaze-motiond.service" "$TMP_DIR/blaze-motiond.service" "$BIN_DIR/blaze-motiond" <<'PYEOF'
import sys

def quote_desktop(p: str) -> str:
    return '"' + p.replace('\\', '\\\\').replace('"', '\\"') + '"' if any(c in p for c in ' \t"') else p

def quote_systemd(p: str) -> str:
    return '"' + p.replace('\\', '\\\\').replace('"', '\\"') + '"' if any(c in p for c in ' \t"') else p

desk_in, desk_out, ui_bin, svc_in, svc_out, daemon_bin = sys.argv[1:7]
desk = open(desk_in).read().replace("Exec=blaze-motion", f"Exec={quote_desktop(ui_bin)}", 1)
open(desk_out, "w").write(desk)

svc = open(svc_in).read().replace("ExecStart=%h/.local/bin/blaze-motiond", f"ExecStart={quote_systemd(daemon_bin)}", 1)
open(svc_out, "w").write(svc)
PYEOF

install -m 0644 "$TMP_DIR/blaze-motion.desktop" "$DATA_DIR/applications/blaze-motion.desktop"
install -m 0644 "$TMP_DIR/blaze-motiond.service" "$CONFIG_DIR/systemd/user/blaze-motiond.service"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$DATA_DIR/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true
fi

"$BIN_DIR/blazectl" install-binds || true

if command -v systemctl >/dev/null 2>&1; then
  systemctl --user daemon-reload || true
  systemctl --user enable --now blaze-motiond.service || true
fi

echo "Blaze Motion installed cleanly to $BIN_DIR"
