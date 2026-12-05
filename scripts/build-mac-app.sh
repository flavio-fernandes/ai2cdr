#!/usr/bin/env bash
# Build "AI to CDR.app" (Apple Silicon) and package it as a .dmg, a .zip and
# a command line tarball. Runs on macOS (locally or on GitHub Actions).
set -euo pipefail

usage() {
    cat <<EOF
Usage: $(basename "$0") [--target TRIPLE] [--out DIR] [--skip-build] [--no-dmg]

Builds the desktop app and the command line tool, then packages:
  DIR/AI-to-CDR-macOS-arm64.dmg   disk image: drag the app onto Applications
  DIR/AI-to-CDR-macOS-arm64.zip   the app, zipped
  DIR/ai2cdr-macOS-arm64.tar.gz   the command line tool

Options:
  --target TRIPLE   Rust target (default: aarch64-apple-darwin)
  --out DIR         Output folder (default: dist)
  --skip-build      Package what is already built (no cargo build)
  --no-dmg          Skip the .dmg (it needs Python 3 to install dmgbuild)
  -h, --help        Show this help
EOF
}

target="aarch64-apple-darwin"
out="dist"
build=1
dmg=1
while [[ $# -gt 0 ]]; do
    case "$1" in
        --target) target="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --skip-build) build=0; shift ;;
        --no-dmg) dmg=0; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done

cd "$(dirname "$0")/.."
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
bin="target/$target/release"
app="$out/AI to CDR.app"
mkdir -p "$out"

echo "== compile ($target)"
if [[ $build -eq 1 ]]; then
    cargo build --release --target "$target" --features gui
fi

echo "== app bundle"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin/ai2cdr-app" "$app/Contents/MacOS/ai2cdr-app"
sed "s/__VERSION__/$version/g" packaging/Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

echo "== icon"
iconset="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" packaging/icon-1024.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" packaging/icon-1024.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"

echo "== sign (ad-hoc: no Apple developer account)"
codesign --force --deep --sign - "$app"
codesign --verify --verbose=2 "$app"

echo "== zip and tarball"
(cd "$out" && rm -f AI-to-CDR-macOS-arm64.zip && ditto -c -k --keepParent "AI to CDR.app" AI-to-CDR-macOS-arm64.zip)
tar -C "$bin" -czf "$out/ai2cdr-macOS-arm64.tar.gz" ai2cdr

if [[ $dmg -eq 1 ]]; then
    echo "== dmg"
    venv="$out/.dmgbuild-venv"
    [[ -x "$venv/bin/dmgbuild" ]] || { python3 -m venv "$venv" && "$venv/bin/pip" install -q "dmgbuild==2.0.0"; }
    rm -f "$out/AI-to-CDR-macOS-arm64.dmg"
    "$venv/bin/dmgbuild" -s packaging/dmg_settings.py \
        -D app="$app" -D background=packaging/dmg-background.png \
        "AI to CDR" "$out/AI-to-CDR-macOS-arm64.dmg"
    hdiutil verify "$out/AI-to-CDR-macOS-arm64.dmg"
    # show what the mounted disk contains
    mnt="$(mktemp -d)"
    hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$out/AI-to-CDR-macOS-arm64.dmg" >/dev/null
    ls -la "$mnt"
    codesign --verify --verbose=1 "$mnt/AI to CDR.app"
    hdiutil detach "$mnt" >/dev/null
fi

echo "== done"
ls -la "$out"
