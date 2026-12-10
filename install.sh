#!/usr/bin/env bash
# Build linux-app-install-helper and install it to ~/.local/bin (no sudo).
# Works on Linux and macOS.
#   ./install.sh            install
#   ./install.sh uninstall  remove
set -euo pipefail

BIN_DIR="${BIN_DIR:-$HOME/.local/bin}"
NAME="linux-app-install-helper"
ALIAS="laih"
# Earlier names of this tool, cleaned up on install / uninstall.
OLD_NAMES="arch-app-install-helper arch-app-ih aih"
cd "$(dirname "$0")"

remove_old() {
    for a in $OLD_NAMES; do
        if [[ -e "$BIN_DIR/$a" || -L "$BIN_DIR/$a" ]]; then rm -f "$BIN_DIR/$a"; fi
    done
}

if [[ "${1:-}" == "uninstall" ]]; then
    remove_old
    rm -f "$BIN_DIR/$NAME" "$BIN_DIR/$ALIAS"
    echo "Removed $NAME and $ALIAS from $BIN_DIR"
    exit 0
fi

if ! command -v cargo >/dev/null; then
    echo "cargo (Rust) not found. Install Rust first, e.g.:" >&2
    echo "  Arch:            sudo pacman -S rust" >&2
    echo "  macOS:           brew install rust" >&2
    echo "  Other distros:   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
    exit 1
fi

cargo build --release --locked
mkdir -p "$BIN_DIR"
install -m755 "target/release/$NAME" "$BIN_DIR/$NAME"
ln -sf "$NAME" "$BIN_DIR/$ALIAS"
remove_old
echo "Installed: $BIN_DIR/$NAME  (short command: $ALIAS)"

case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo
       echo "Note: $BIN_DIR is not in your PATH. Add this to ~/.bashrc or ~/.zshrc (macOS):"
       echo "  export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
