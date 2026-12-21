#!/usr/bin/env bash
# Build a release and install it for this user: the binary in ~/.local/bin, plus the desktop
# file and icon. Run it again to update.
set -euo pipefail
cd "$(dirname "$0")"

cargo build --release -p app

bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
install -Dm755 target/release/taqueria "$bin/taqueria"
install -Dm644 packaging/taqueria.desktop "$data/applications/taqueria.desktop"
install -Dm644 assets/brand/logo.png "$data/icons/hicolor/1024x1024/apps/taqueria.png"
update-desktop-database "$data/applications" 2>/dev/null || true
gtk-update-icon-cache -q "$data/icons/hicolor" 2>/dev/null || true

echo "installed $bin/taqueria"
case ":$PATH:" in *":$bin:"*) ;; *) echo "note: $bin is not on PATH" ;; esac
