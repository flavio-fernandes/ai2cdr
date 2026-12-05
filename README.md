# AI to CDR

Convert Adobe Illustrator (`.ai`) files to CorelDRAW (`.cdr`) files, for laser cutters
and engravers that are driven from CorelDRAW.

It's a small Mac app (Apple Silicon): drop `.ai` files on the window and a `.cdr`
file appears next to each one. There's also a command line tool.

## Install (Mac)

1. Download **`AI-to-CDR-macOS-arm64.dmg`** from the
   [latest release](https://github.com/flavio-fernandes/ai2cdr/releases/latest).
2. Open it and drag **AI to CDR** onto the **Applications** folder in the window.
3. The first time, macOS blocks it because the app is not from the App Store or a
   registered Apple developer. Open it once, then go to
   **System Settings > Privacy & Security**, scroll down and click **Open Anyway**.
   (Or in Terminal: `xattr -dr com.apple.quarantine "/Applications/AI to CDR.app"`.)

## Use

* Drop one or more `.ai` files on the window, or click **Choose .ai files...**
* The `.cdr` file is saved in the same folder with the same name
  (`heron.ai` becomes `heron.cdr`). Existing files are never overwritten: you get
  `heron-2.cdr` instead.
* Warnings tell you about anything that could not be converted (see below).

Command line:

```bash
ai2cdr heron.ai                 # writes heron.cdr
ai2cdr -f *.ai                  # convert many, overwrite existing .cdr files
ai2cdr --svg heron.ai           # also writes heron.preview.svg to check what was read
ai2cdr --help
```

## What gets converted

| Illustrator | CorelDRAW |
|---|---|
| Artboard size | Page size |
| Layers (names and order) | Layers |
| Paths, compound paths, rectangles | Curves |
| Fill color | Uniform fill (Grayscale or RGB) |
| Stroke color and width | Outline (zero-width strokes become hairlines) |

Laser software usually picks cut vs. engrave by outline color (for example red RGB
255,0,0 for cutting), so colors are kept exactly: RGB stays RGB, gray stays gray.
CMYK colors are converted to RGB (CMYK 0,100,100,0 becomes RGB 255,0,0).

Not converted (you get a warning):

* **Text**: in Illustrator, select it and use *Type > Create Outlines* first.
* **Clipping masks**: the hidden parts would show. Use *Object > Clipping Mask >
  Release* or *Pathfinder > Crop* first.
* Images, gradients and patterns.
* Hidden layers are skipped.
* Only the first artboard.

The `.ai` file must be saved with *Create PDF Compatible File* checked (Illustrator's
default).

## How it works

Modern `.ai` files are PDF files inside, so the drawing is read with
[lopdf](https://crates.io/crates/lopdf).

The CorelDRAW format is not published. `ai2cdr` writes the CorelDRAW X6 (version 16)
format, which CorelDRAW X6 through 2025 open. It was worked out by comparing an
Illustrator file with the `.cdr` that CorelDRAW itself produced when importing it,
helped by the [libcdr](https://github.com/LibreOffice/libcdr) reader and the
[re-lab](https://github.com/renyxa/re-lab) notes. Parts of the file whose meaning is
not fully known (page preferences, master page, layer settings) are copied from that
CorelDRAW file (`assets/template`); the geometry, colors, outline widths, names and
page size are generated.

Checks:

* For the sample drawing, every curve matches the CorelDRAW conversion: same
  points, node types, colors, outline widths and bounding boxes
  (`tools/cdrcompare.py`).
* The output opens in libcdr (the CorelDRAW reader used by Inkscape and LibreOffice),
  and renders the same as the original (`tools/cdr2svg.py`).

If a file doesn't open in CorelDRAW, please
[open an issue](https://github.com/flavio-fernandes/ai2cdr/issues) and attach the
`.ai` file if you can.

## Build from source

```bash
cargo test
cargo build --release                  # command line tool: target/release/ai2cdr
cargo build --release --features gui   # desktop app: target/release/ai2cdr-app
scripts/build-mac-app.sh               # on a Mac: dist/AI-to-CDR-macOS-arm64.dmg (+ .zip)
python3 tools/make_art.py              # regenerate the icon and .dmg background
```

Every push to `main` builds the Mac app on GitHub Actions; the `.dmg` and `.zip` are
attached to the CI run. Pushing a `v*` tag publishes them as a GitHub release.

## License

MIT. CorelDRAW is a trademark of Corel Corporation, and Illustrator is a trademark of
Adobe. This project is not affiliated with either.
