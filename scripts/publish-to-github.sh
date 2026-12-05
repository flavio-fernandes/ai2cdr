#!/usr/bin/env bash
# One-time setup: push the ai2cdr code from a git bundle to GitHub, set the repo
# metadata, and (optionally) tag a release so GitHub Actions builds the Mac app.
set -euo pipefail

REPO="flavio-fernandes/ai2cdr"
DESCRIPTION="Convert Adobe Illustrator (.ai) files to CorelDRAW (.cdr) for laser cutting. Drag-and-drop Mac app (Apple Silicon) and CLI, written in Rust."
HOMEPAGE="https://github.com/${REPO}/releases/latest"
TOPICS="rust,coreldraw,cdr,adobe-illustrator,illustrator,laser-cutting,laser-engraving,file-converter,macos,apple-silicon,egui"

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Steps (each one stops the script if it fails):
  1. clone   the bundle into DIR (skipped if DIR is already a clone)
  2. push    branch main to github.com/${REPO}
  3. meta    set description, homepage, topics and repo settings
  4. tag     push tag TAG, which makes GitHub Actions build the Mac app
             and publish it as a release (only with --tag)

Options:
  -b, --bundle FILE   git bundle to clone (default: ./ai2cdr.bundle)
  -d, --dir DIR       where to clone (default: ~/projects/ai2cdr)
  -t, --tag TAG       also push release tag TAG, e.g. v0.1.0
      --meta-only     only step 3
  -n, --dry-run       print the commands without running them
  -h, --help          show this help

Needs: git and the GitHub CLI (gh) logged in with access to ${REPO}.
EOF
}

bundle="./ai2cdr.bundle"
dir="${HOME}/projects/ai2cdr"
tag=""
meta_only=0
dry=0
while [[ $# -gt 0 ]]; do
    case "$1" in
        -b|--bundle) bundle="$2"; shift 2 ;;
        -d|--dir) dir="$2"; shift 2 ;;
        -t|--tag) tag="$2"; shift 2 ;;
        --meta-only) meta_only=1; shift ;;
        -n|--dry-run) dry=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done

run() {
    printf '+ %s\n' "$*"
    if [[ $dry -eq 0 ]]; then "$@"; fi
}

echo "== checks"
command -v git >/dev/null || { echo "git not found" >&2; exit 1; }
command -v gh >/dev/null || { echo "gh not found (brew install gh)" >&2; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "gh is not logged in (gh auth login)" >&2; exit 1; }
gh repo view "$REPO" --json name >/dev/null || { echo "cannot see $REPO with gh" >&2; exit 1; }

if [[ $meta_only -eq 0 ]]; then
    echo "== 1. clone"
    if git -C "$dir" rev-parse --git-dir >/dev/null 2>&1; then
        echo "already a git clone: $dir"
    else
        [[ -f "$bundle" ]] || { echo "bundle not found: $bundle" >&2; exit 1; }
        # list-heads works outside a repo (verify does not)
        run git bundle list-heads "$bundle"
        run mkdir -p "$(dirname "$dir")"
        run git clone -b main "$bundle" "$dir"
    fi

    echo "== 2. push"
    if [[ "$(gh config get git_protocol 2>/dev/null || true)" == "ssh" ]]; then
        url="git@github.com:${REPO}.git"
    else
        url="https://github.com/${REPO}.git"
        run gh auth setup-git
    fi
    run git -C "$dir" remote set-url origin "$url"
    run git -C "$dir" push -u origin main
fi

echo "== 3. meta"
run gh repo edit "$REPO" \
    --description "$DESCRIPTION" \
    --homepage "$HOMEPAGE" \
    --add-topic "$TOPICS" \
    --enable-issues=true \
    --enable-wiki=false \
    --enable-projects=false \
    --delete-branch-on-merge=true

if [[ -n "$tag" ]]; then
    echo "== 4. tag"
    if git -C "$dir" rev-parse -q --verify "refs/tags/$tag" >/dev/null 2>&1; then
        echo "tag $tag already exists locally"
    else
        run git -C "$dir" tag -a "$tag" -m "AI to CDR $tag"
    fi
    run git -C "$dir" push origin "$tag"
    echo "Release build started: https://github.com/${REPO}/actions"
fi

echo "== done: https://github.com/${REPO}"
