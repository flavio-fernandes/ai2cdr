#!/usr/bin/env bash
# One-time setup: push the ai2cdr code from a git bundle to GitHub, set the repo
# metadata, and (optionally) tag a release so GitHub Actions builds the Mac app.
# Safe to re-run: finished steps are detected and skipped.
set -euo pipefail

REPO="flavio-fernandes/ai2cdr"
DESCRIPTION="Convert Adobe Illustrator (.ai) files to CorelDRAW (.cdr) for laser cutting. Drag-and-drop Mac app (Apple Silicon) and CLI, written in Rust."
HOMEPAGE="https://github.com/${REPO}/releases/latest"
TOPICS="rust,coreldraw,cdr,adobe-illustrator,illustrator,laser-cutting,laser-engraving,file-converter,macos,apple-silicon,egui"

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

First checks everything it needs (nothing is changed if a check fails), then:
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
  -n, --dry-run       run the checks, print the commands, change nothing
  -h, --help          show this help

Needs: git, and the GitHub CLI (gh) logged in as an admin of ${REPO}.
Pushing over https also needs the gh token's "workflow" scope (the code has
GitHub Actions workflows); the checks tell you how to add it.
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

# absolute path, because later git commands run with -C "$dir"
if [[ -f "$bundle" ]]; then
    bundle="$(cd "$(dirname "$bundle")" && pwd)/$(basename "$bundle")"
fi

run() {
    printf '+ %s\n' "$*"
    if [[ $dry -eq 0 ]]; then "$@"; fi
}

fail() {
    echo "check failed: $*" >&2
    exit 1
}

echo "== checks"
command -v git >/dev/null || fail "git not found"
command -v gh >/dev/null || fail "gh not found (brew install gh)"
auth="$(gh auth status --hostname github.com 2>&1)" || fail "gh is not logged in (run: gh auth login)"
echo "ok: gh logged in"

perm="$(gh repo view "$REPO" --json viewerPermission --jq .viewerPermission 2>/dev/null)" \
    || fail "gh cannot see $REPO"
[[ "$perm" == "ADMIN" ]] || fail "you need admin on $REPO to edit its settings (gh says: $perm)"
echo "ok: admin on $REPO"

protocol="$(gh config get git_protocol --host github.com 2>/dev/null || true)"
if [[ "$protocol" == "ssh" ]]; then
    url="git@github.com:${REPO}.git"
    echo "ok: pushing over ssh (workflow scope not needed)"
else
    url="https://github.com/${REPO}.git"
    if [[ $meta_only -eq 0 ]] && ! grep -q "'workflow'" <<<"$auth"; then
        fail "your gh token lacks the 'workflow' scope, which GitHub requires to push
       files under .github/workflows. Add it (opens the browser), then re-run:
         gh auth refresh --hostname github.com --scopes workflow"
    fi
    echo "ok: pushing over https with workflow scope"
fi

if [[ $meta_only -eq 0 ]] && ! git -C "$dir" rev-parse --git-dir >/dev/null 2>&1; then
    [[ -f "$bundle" ]] || fail "bundle not found: $bundle"
    # list-heads works outside a repo (verify does not)
    git bundle list-heads "$bundle" | grep -q 'refs/heads/main$' || fail "$bundle has no main branch"
    echo "ok: bundle has main"
fi
[[ -z "$tag" || "$tag" =~ ^v[0-9] ]] || fail "tag should look like v0.1.0 (release builds run on v* tags)"

if [[ $meta_only -eq 0 ]]; then
    echo "== 1. clone"
    if git -C "$dir" rev-parse --git-dir >/dev/null 2>&1; then
        echo "already a clone: $dir"
        if [[ -f "$bundle" ]]; then
            # pick up a newer bundle (fast-forward only, never rewrites)
            run git -C "$dir" pull --ff-only "$bundle" main
        fi
    else
        run mkdir -p "$(dirname "$dir")"
        run git clone -b main "$bundle" "$dir"
    fi

    echo "== 2. push"
    [[ "$protocol" == "ssh" ]] || run gh auth setup-git --hostname github.com
    if [[ $dry -eq 0 ]]; then
        run git -C "$dir" remote set-url origin "$url"
        if [[ "$(git ls-remote "$url" refs/heads/main | cut -f1)" == "$(git -C "$dir" rev-parse main)" ]]; then
            echo "skip: main is already up to date on GitHub"
        else
            run git -C "$dir" push -u origin main
        fi
    else
        run git -C "$dir" remote set-url origin "$url"
        run git -C "$dir" push -u origin main
    fi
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
        echo "skip: tag $tag already exists locally"
    else
        run git -C "$dir" tag -a "$tag" -m "AI to CDR $tag"
    fi
    run git -C "$dir" push origin "$tag"
    echo "Release build started: https://github.com/${REPO}/actions"
fi

echo "== done: https://github.com/${REPO}"
