# ai2cdr project notes

## Goal
Iza needs her Illustrator files (.ai) as CorelDRAW files (.cdr) for a laser cutter that is
driven by CorelDRAW 2021. `ai2cdr` is a Rust Mac app (Apple Silicon) + CLI that converts
.ai in, .cdr out. Repo: https://github.com/flavio-fernandes/ai2cdr

## Status (2026-12-04)
- Converter works: Iza's sample `heron.ai` converts to a .cdr whose 1095 curves match the
  .cdr CorelDRAW itself produced from that file (points, node types, colors, outline widths,
  bounding boxes). libcdr opens it; renders identical to the original.
- Not yet verified in real CorelDRAW 2021 (needs Iza / the laser PC).
- GitHub: CI green on Linux and macOS (macos-latest = macOS 26 arm64). Every push to main
  builds `AI-to-CDR-macOS-arm64.dmg` (drag-to-Applications window, app icon) and `.zip`,
  attached to the CI run as an artifact.
- v0.1.0 released 2026-12-04: https://github.com/flavio-fernandes/ai2cdr/releases/tag/v0.1.0
  (.dmg, .zip, CLI tarball). Next: Iza tests a converted file in CorelDRAW 2021 on the laser.

## Access
- Claude GitHub App is installed on the repo: Claude can push branches/commits and read CI.
- Tag pushes from Claude's session are refused (403): Gute pushes release tags.
- Repo settings (description, topics, features) can't be changed from a Claude session;
  use `gh repo edit` locally (scripts/publish-to-github.sh does it).

## Format decisions
- Write CorelDRAW X6 (v16) zip format (`CDRG`): opens in CorelDRAW X6 through 2025.
  Matches the version of the sample .cdr (CoreVersion 1600).
- Most chunks are 16-byte refs (stream, length, offset) into content/data/*.dat.
- Generated: geometry, node types, fills/outlines (+ JSON style strings), layers, page size.
  Copied from the CorelDRAW sample: mcfg/pref, master page, special layers, identity
  transforms, styles/color files (assets/template).
- CorelDRAW lists top-most layer/object first (reverse of PDF painting order).
- Units 1/254000 in; origin at page center, y up.
- Node types: 0x0c closed-subpath start, 0x44 line, 0x84 curve end, 0xc0 control,
  closing node 0x48/0x88 (repeats start), open start 0x04; +0x01 on outline-only curves.
- libcdr ignores X6 fills (its bug); tools/cdr2svg.py renders fills for checking.

## Limits (warned in the app)
Text (outline it first), clipping masks, images, gradients/patterns, hidden layers,
extra artboards. CMYK becomes RGB.
