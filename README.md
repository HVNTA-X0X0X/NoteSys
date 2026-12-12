# NoteSys

**Native Rust notetaking—pure `wgpu`, zero Electron, zero lock-in.**

NoteSys v0.6.0 is a local-first Windows desktop workspace uniting low-latency vector handwriting, native GoodNotes 6 `.goodnotes` migration, PDF annotation, a Word-familiar rich-text editor, an Apple Finder-style document browser, and a 65% Notion / 35% Obsidian Knowledge workspace in one fast native executable.

## What Ships in NoteSys v0.6.0

- **Pure WGPU Graphics Pipeline (`src/main.rs`, `crates/notesys-setup/`):** Ships strictly on `wgpu` (DX12 primary on Windows with automatic `Backends::all()` fallback). Legacy OpenGL (`glow`) has been removed for faster compiles and a leaner binary.
- **Precision Vector Ink & PDF Canvas (`src/ui/canvas/`, `src/engine/`):**
  - 6 writing feels including zero-overshoot **Midpoint Quadratic Bézier** (`WritingFeel::MidpointBezier`), velocity-adaptive EMA, Arithmetic Mean, Spring-Mass, Catmull-Rom Spline, and Direct.
  - Incremental O(1)-per-sample streaming vector tessellation, explicit `single_dot` and `long_dot` capsule micro-strokes (crisp umlauts, i-dots, and punctuation), strict IEEE-754 finiteness guards, and background 512 px ink tile caching.
  - Cursor- and pinch-locked zoom with fixed inter-page gap compensation (`viewport.rs`), textured Procreate-compatible graphite & watercolour brushes, precision segment eraser, hold-to-snap geometry, flowchart connectors, and WASAPI audio-synced ink.
- **Native GoodNotes 6 Importer (`src/migrate/goodnotes.rs`):** Pure-Rust Apple `bv41` LZ4 + `tpl\0` stroke decoder, `index.events.pb` multi-PDF LexoRank page ordering, snapped shapes, typed text boxes, placed images, and CRDT tombstone filtering—converting `.goodnotes` packages directly into verified `.notesysnote` archives.
- **3D Folder Peek & Apple macOS Finder UI (`src/ui/folder_3d_peek.rs`, `src/ui/library_finder.rs`, `src/ui/library_view.rs`):**
  - Unified cubic Bézier S-curve 3D folder mesh with 5 staggered pocket-contained notebook cards, zero-rebound supercritical close physics, and click-to-open directly from fanned previews.
  - **Icons | List | Columns (Finder)** view switcher with horizontal Miller Columns, right-hand Preview/Inspector pane, and clickable bottom Path Bar.
  - Edit folder name & color anytime, move documents and folders anywhere (including 1-click *Move Out to Parent* with cycle protection), and background-threaded recursive folder ZIP export (`.notesysnote` or `.pdf`).
- **65% Notion / 35% Obsidian NSM Knowledge Workspace (`src/ui/knowledge.rs`, `src/ui/knowledge_sidebar.rs`, `src/ui/knowledge_snippets.rs`, `src/ui/knowledge_embed.rs`, `src/ui/knowledge_reading.rs`, `src/ui/blocks.rs`):**
  - Primary **Notion** 23-block canvas (`Notion | Live | Edit | Split | Reading`) with drag handles (`⋮⋮`), collapsible **Toggle Headings**, inline databases, synced blocks, page covers/icons, and collapsible inline page properties.
  - **Obsidian** foundation underneath: local Markdown vaults, single-pane Live Preview, `[[wikilinks]]`, `![[Note#Heading]]` transclusion cards, callouts, striped Markdown tables, interactive task checkboxes, collapsible Markdown headings, collapsible sidebar folder/sub-note trees, backlinks, Dataview/QuickJS, and interactive link graphs.
- **WordCraft Rich-Text Editor (`src/ui/text_editor.rs`):** Per-character formatting, styles, lists, tables, footnotes, `Ctrl+Wheel` and trackpad pinch zoom (`50%–200%`), focus/typewriter mode, and native export to `.docx`, `.md`, `.html`, `.rtf`, and `.txt`.
- **Study Decks, Focus Flight & Serverless P2P Collab:** FSRS v4 / SM-2 flashcards, exam concealment, Focus Flight timer, on-device OCR & inline handwritten math solving, plus zero-server LAN P2P collaboration with `notesys://collab/<ip>:<port>#<pin>` tickets and BYO-Cloud CRDT delta sync.

## Build, Run & Update Dependencies

Requires Rust `1.92` (`edition = "2024"`) with the MSVC toolchain on Windows 11.

```powershell
# Run source audit, workspace tests, release build, and installer packaging
.\scripts\build_v38.ps1

# Safely update Windows toolchains & dependencies via winget, pip, npm, and cargo
# (automatically syncs THIRD_PARTY_NOTICES.md and rolls back Cargo.lock on failure)
.\scripts\update_deps.ps1

# Run in debug mode (control logs with NOTESYS_LOG=off|error|warn|info|debug)
cargo run

# Run workspace tests
cargo test --workspace
```

## Installer (`NoteSys-Setup.exe`)

`crates/notesys-setup` is a native pure-WGPU `egui` installer carrying a compressed `NoteSys.exe` payload packed by `crates/notesys-pack` (or use `installer/NoteSys.iss` with `-Inno` for Inno Setup).

## License

MIT License (see `LICENSE` and `THIRD_PARTY_NOTICES.md`).
