#!/usr/bin/env bash
# Build "AI to CDR.app" (Apple Silicon) and zip it for download.
set -euo pipefail

usage() {
    cat <<EOF
Usage: $(basename "$0") [--target TRIPLE] [--out DIR] [--skip-build]

Builds the desktop app and the command line tool, then packages:
  DIR/AI-to-CDR-macOS-arm64.zip   the app (drag to Applications)
  DIR/ai2cdr-macOS-arm64.tar.gz   the command line tool

Options:
  --target TRIPLE   Rust target (default: aarch64-apple-darwin)
  --out DIR         Output folder (default: dist)
  --skip-build      Package what is already built
  -h, --help        Show this help
EOF
}

target="aarch64-apple-darwin"
out="dist"
build=1
while [[ $# -gt 0 ]]; do
    case "$1" in
        --target) target="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --skip-build) build=0; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done

cd "$(dirname "$0")/.."
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

if [[ $build -eq 1 ]]; then
    cargo build --release --target "$target" --features gui
fi

bin="target/$target/release"
app="$out/AI to CDR.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin/ai2cdr-app" "$app/Contents/MacOS/ai2cdr-app"
sed "s/__VERSION__/$version/g" packaging/Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# ad-hoc signature (no Apple developer account); Apple Silicon requires a signature
codesign --force --deep --sign - "$app"
codesign --verify --verbose=2 "$app"

(cd "$out" && rm -f AI-to-CDR-macOS-arm64.zip && ditto -c -k --keepParent "AI to CDR.app" AI-to-CDR-macOS-arm64.zip)
tar -C "$bin" -czf "$out/ai2cdr-macOS-arm64.tar.gz" ai2cdr
ls -la "$out"
