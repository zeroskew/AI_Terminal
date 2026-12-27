#!/usr/bin/env bash
# Builds AI Terminal on Linux.
#     ./build.sh                  release build, copied into dist/
#     ./build.sh install          release build, installed for this user (~/.local) with a menu entry
#     ./build.sh uninstall        removes what install added (settings stay)
#     ./build.sh package <tag>    ai_terminal-linux-<arch>.zip for the GitHub release <tag>, in dist/
#     ./build.sh test             unit tests (any other arguments go to cargo as they are)
# Needs a Rust toolchain (rustup.rs) and a C compiler (gcc), for the bundled SQLite.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

bin_dir="$HOME/.local/bin"
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop="$data_dir/applications/ai_terminal.desktop"
icon="$data_dir/icons/hicolor/256x256/apps/ai_terminal.png"
built="${CARGO_TARGET_DIR:-target}/release/ai_terminal"

refresh_menu() {
    if command -v update-desktop-database >/dev/null; then update-desktop-database -q "$data_dir/applications" || true; fi
}

case "${1:-release}" in
    release)
        cargo build --release
        mkdir -p dist
        # Replaced, not overwritten: a running program's file can't be written to.
        install -m 755 "$built" dist/ai_terminal
        cp README.md dist/
        echo "dist/ai_terminal is ready."
        ;;
    install)
        cargo build --release
        install -Dm 755 "$built" "$bin_dir/ai_terminal"
        install -Dm 644 assets/icon_256.png "$icon"
        mkdir -p "$(dirname "$desktop")"
        # The full path: ~/.local/bin isn't on every desktop's PATH.
        while IFS= read -r line; do
            if [[ $line == Exec=* ]]; then line="Exec=\"$bin_dir/ai_terminal\""; fi
            printf '%s\n' "$line"
        done < assets/ai_terminal.desktop > "$desktop"
        refresh_menu
        echo "Installed $bin_dir/ai_terminal ($("$bin_dir/ai_terminal" --version))."
        ;;
    uninstall)
        rm -f -- "$bin_dir/ai_terminal" "$desktop" "$icon"
        refresh_menu
        echo "Removed. Settings are still in $data_dir/ai_terminal."
        ;;
    package)
        # The build gets the release's version: with another one the app would keep updating.
        tag="${2:-}"
        [[ $tag =~ ^v[0-9]{4}\.[0-9]{2}\.[0-9]{2}-[0-9]{4}$ ]] || { echo "Usage: ./build.sh package v<YYYY.MM.DD-HHMM>  (the release's tag)" >&2; exit 1; }
        AI_TERMINAL_VERSION="${tag#v}" cargo build --release
        mkdir -p dist
        zip="dist/ai_terminal-linux-$(uname -m).zip"
        rm -f -- "$zip"
        python3 - "$zip" "$built" <<'PY'
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED)
for src, name, mode in [(sys.argv[2], "ai_terminal", 0o755), ("assets/ai_terminal.desktop", "ai_terminal.desktop", 0o644), ("assets/icon_256.png", "ai_terminal.png", 0o644)]:
    info = zipfile.ZipInfo(name)
    info.external_attr = (0o100000 | mode) << 16
    info.compress_type = zipfile.ZIP_DEFLATED
    z.writestr(info, open(src, "rb").read())
z.close()
PY
        echo "$zip is ready. To add it to the release:  gh release upload $tag $zip"
        ;;
    *)
        exec cargo "$@"
        ;;
esac
