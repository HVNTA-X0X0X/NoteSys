# NoteSys

**The future of notetaking—built in native Rust.**

NoteSys is a local-first Windows desktop workspace uniting low-latency vector handwriting, PDF annotation, a Word-familiar rich-text editor, infinite whiteboards, relational Knowledge vaults, and active-recall study tools in one fast executable. Zero Electron, zero cloud lock-in, zero AI bloat.

## What ships in NoteSys v0.5.4

- **Vector Ink & PDF Canvas (`src/ui/canvas/`, `src/engine/`):** Hardware stylus capture with velocity-adaptive smoothing, Catmull-Rom splines, pressure/tilt ribbons, textured Procreate-compatible graphite and watercolour stamp brushes (`graphite.rs`), precision segment-splitting eraser, hold-to-snap geometry, flowchart connectors, WASAPI audio-synced ink, and background 512 px ink tile caching (`inkraster.rs`, `inkcache.rs`).
- **Rich Text Document Editor (`src/ui/text_editor.rs`):** Per-character styling, styles, lists, tables, footnotes, find & replace, page setup, focus/typewriter mode, and native export to `.docx`, `.md`, `.html`, `.rtf`, and `.txt`.
- **Offline Knowledge & Markdown Vaults (`src/ui/knowledge.rs`, `src/ui/knowledge_vault.rs`, `src/ui/knowledge3.rs`):** Mount any local Markdown folder with YAML frontmatter, Bases (table, list, cards, Kanban, offline map), Tasks queries, Dataview / DataviewJS, sandboxed QuickJS plugins, interactive link graphs, relational databases, and Knowledge 3.0 visual workspaces (3D Universe, Daily Journal, Edgeless Canvas, Visual Tile Boards).
- **Study Decks & Focus Flight (`src/ui/study_view.rs`, `src/ui/flight.rs`):** Spaced-repetition flashcards (FSRS v4 and SM-2), exam mode with non-destructive answer-layer concealment, image occlusion, study tape, and an interactive Focus Flight boarding pass and world-map timer.
- **NSM UI (`crates/notesys-design-system/`, `src/ui/nsm/mod.rs`):** True-black AMOLED and crisp neutral Light themes, strict 4 px concentric geometry, analytical spring physics, zero idle GPU burn when settled, `Ctrl+K` Command Palette, `Ctrl+Shift+N` Quick Capture, and Document Time Machine.
- **100% On-Device OCR, Math & TTS (`crates/apex-ocr-core/`, `src/engine/`):** Offline text recognition, inline handwritten math solving with step-by-step explanations, speech synthesis, dictation, and `.ics` extraction—everything stays on your machine.

## Build & Run

Requires Rust `1.92` (`edition = "2024"`) with the MSVC toolchain on Windows.

```powershell
# Run workspace tests
cargo test --workspace

# Run in debug mode
cargo run

# Build optimized standalone executable (target/release/notesys.exe)
cargo build --release

# Full Windows audit, test, release build, and installer packaging
.\scripts\build_v38.ps1
```

## Installer (`NoteSys-Setup.exe`)

`crates/notesys-setup` is a native egui installer carrying a compressed `NoteSys.exe` payload appended by `crates/notesys-pack`:

```powershell
cargo build --release -p notesys -p notesys-setup -p notesys-pack
mkdir dist
target\release\notesys-pack.exe target\release\NoteSys-Setup.exe target\release\notesys.exe dist\NoteSys-Setup.exe
```

Setup installs `NoteSys.exe` and `Uninstall.exe` to `C:\Program Files\NoteSys` (configurable), creates `%LOCALAPPDATA%\NoteSys` for caches and logs and `Documents\NoteSys` (`notebooks`, `profile`) for user data, registers `.notes` file associations, and adds shortcuts. Double-clicking a `.notes` file hands it to the running NoteSys instance without duplicating an existing library entry.

Optional desktop cloud folder mirroring (iCloud Drive, Google Drive, OneDrive, Dropbox, Proton Drive) always writes to `Documents\NoteSys` first, then mirrors saved notebooks into the selected service's local sync folder. Silent CLI flags: `NoteSys-Setup.exe --silent [--dir <folder>] [--no-shell] [--no-associate] [--cloud dropbox,onedrive]` and `Uninstall.exe --uninstall --silent`.

## First Run & Security

- **Local profile & DPAPI cloud vault:** Profile metadata is stored locally in `Documents\NoteSys\profile\account.json` with a keyed integrity checksum. Cloud OAuth tokens, client secrets, WebDAV passwords, and CloudKit tokens are encrypted at rest with Windows DPAPI (`CryptProtectData`) in `vault.bin` and never written to plaintext config files. See [PRIVACY.md](PRIVACY.md) and [LICENSE](LICENSE).
- **Password locking (`src/model/lock.rs`, `src/model/masterlock.rs`):** Locked notebooks are wrapped in an authenticated ChaCha20-Poly1305 envelope keyed via Argon2id (64 MiB, 3 passes) with KDF parameters and salt bound as associated data. Locked notebooks leak no plaintext thumbnails or search snippets into the library index, and keys remain in memory only.

## Inline Math Assist & Connectors

- **Math Assist (`src/engine/mathink.rs`):** Write an expression ending in `=` with the stylus and pause briefly to render the answer in blue ink (`12+30=` → `42`, raised digits for exponents, linear equations like `2x+5=17=` → `x = 6`). Tap `?` for step-by-step working; toggle in Settings > Document Editing.
- **Flowchart Connectors (`src/model/connectors.rs`):** Drag from one shape to another to attach obstacle-routing Elbow, Straight, or Curved connectors that follow moves and resizes automatically.

## Pencil Engine & Procreate Brushes

- **Built-in stamp brushes (`src/engine/graphite.rs`):** HB Pencil, 6B Pencil, Coloured Pencil, Crayon, and Watercolour accumulated into a coverage buffer and gated by page-fixed paper grain (`assets/brushes/*_grain.png`).
- **Procreate import (`src/engine/procreate.rs`):** Drop `.brush` or `.brushset` archives onto the window or import from the Pencil popover. Imported brushes embed inside notebooks that use them so strokes render identically across machines.

## Performance Architecture

- **Non-blocking incremental autosave (`src/model/saver.rs`, `src/model/archive.rs`):** Background snapshots share immutable stroke buffers and assets, copy unchanged compressed entries verbatim, and replace files via atomic rename of a synced temp file.
- **Vectorized 512 px ink tile cache (`src/engine/inkraster.rs`, `src/engine/inkcache.rs`):** Dense pages rasterize off the UI thread using exact integer scanline spans and premultiplied blending while keeping vectors as the live source of truth.
- **Background PDF & image decoding (`src/engine/asyncload.rs`):** LIFO worker queues decode images and render PDF pages off the UI thread with bounded dimensions and low-res stand-ins so scrolling stays smooth.
- **Spatial indexing & zero-idle repaints (`src/engine/spatial.rs`, `src/perf.rs`):** Quadtree culling, incremental stroke insertion, and settled spring detection keep idle CPU/GPU usage near zero.

Run the release benchmarks locally:

```powershell
cargo test --release -p notesys bench_ -- --ignored --nocapture --test-threads=1
```

## Workspace Layout

- `src/` — NoteSys desktop application (`notesys`: `eframe`/`egui` with WGPU primary backend, `model/`, `engine/`, `ui/`, `cloud/`, `ocr/`, `i18n/`).
- `crates/notesys-core` — GUI-independent document model and engine.
- `crates/notesys-design-system` — Semantic tokens, OKLCH/WCAG utilities, NSM UI motion/spring physics, Kokonut primitives, and layout math.
- `crates/notesys-renderer` — Viewport culling, dirty-rect tracking, and tile scheduling primitives.
- `crates/notesys-text` — Grapheme, Markdown, and text layout primitives.
- `crates/notesys-print` — Native document print pipeline.
- `crates/apex-ocr-core` — Local ONNX OCR, preprocessing, layout reconstruction, and spell/math helpers.
- `crates/notesys-setup` & `crates/notesys-pack` — Windows installer stub and payload packer.

## Credits

- `src/engine/fuzzy.rs` and the straight-line fit in `src/engine/gestures.rs` are adapted from [viveNotes](https://github.com/AquilaIgnis/viveNotes) (`FuzzyMatcher`, `StraightLineFit`) with the author's permission under the Source First License 1.1.
- `src/engine/math.rs`, dark-paper ink adaptation (`RgbaColor::adapt_for_dark`), SVG export (`src/engine/svg_io.rs`), library backup, and rectangle-lasso utilities draw from `nebo-rs` (MIT license).
