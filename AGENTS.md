# NoteSys v0.6.0 — Native Rust (`egui` / Pure `wgpu`) Architecture

NoteSys is a pure-Rust, local-first native Windows desktop workspace (`egui` + pure `wgpu` DX12, zero `glow`, zero Electron, zero webviews).

## Version & Single Source of Truth

- **Current version:** `v0.6.0` (read dynamically from `Cargo.toml` via `env!("CARGO_PKG_VERSION")` in `src/brand.rs`).
- Enforced across `Cargo.toml`, `crates/notesys-print/Cargo.toml`, `crates/notesys-setup/Cargo.toml`, `assets/brand/notesys.rc`, `installer/NoteSys.iss`, `AGENTS.md`, and `README.md` by `tools/audit_v38_stack.py`.

## Core Workspace Architecture

- **Pure WGPU Rendering (`src/main.rs`, `crates/notesys-setup/`):** DX12 primary backend on Windows with `Backends::all()` WGPU fallback; `glow` is completely removed for smaller binaries and faster builds.
- **Handwriting & Vector Ink (`src/engine/smoothing_core.rs`, `src/engine/smoothing.rs`, `src/ui/canvas/`):**
  - 6 writing feels including zero-overshoot **Midpoint Quadratic Bézier** (`WritingFeel::MidpointBezier`).
  - Incremental O(1)-per-sample streaming vector tessellation (`TAIL = 4`, 2-sample chunk commits).
  - Explicit `single_dot` and `long_dot` capsule micro-stroke rendering (crisp umlauts, i-dots, punctuation) + strict IEEE-754 `sample_is_finite` guards.
  - Cursor- and pinch-locked viewport zoom (`src/ui/canvas/viewport.rs`) with fixed-gap compensation (`row_gap_y_at`).
  - Cleanly named canvas tool modules: `selection_tools.rs`, `measurement_tools.rs`, and `document_tools.rs`.
- **Native GoodNotes 6 Importer (`src/migrate/goodnotes.rs`):** Pure-Rust Apple `bv41`/`bv4-` LZ4 decompressor + `tpl\0` stroke decoder + `index.events.pb` multi-PDF LexoRank page graph + snapped shapes, text boxes, placed images, and CRDT tombstone filtering converting directly to `.notesysnote`.
- **Library & Apple macOS Finder UI (`src/ui/library_view.rs`, `src/ui/library_finder.rs`, `src/ui/folder_3d_peek.rs`):**
  - Seamless 3D Folder Peek with unified cubic Bézier S-curve GPU backplate mesh, 5 staggered pocket-contained cards, and zero-rebound supercritical closing physics.
  - Icons / List / Apple Finder Miller Columns switcher, right-hand Preview Inspector, and clickable bottom Path Bar.
  - Edit folder name & color anytime, move folders & documents anywhere with cycle protection, and off-thread recursive folder ZIP export (`.notesysnote` or `.pdf`).
- **65% Notion / 35% Obsidian NSM Knowledge Workspace (`src/ui/knowledge.rs`, `src/ui/knowledge_sidebar.rs`, `src/ui/knowledge_snippets.rs`, `src/ui/knowledge_embed.rs`, `src/ui/knowledge_reading.rs`, `src/ui/blocks.rs`):**
  - Calm 3-pane NSM shell (replaces the former 18-icon ribbon): `nsm::search_trigger`, collapsible Favorites, nested folder/sub-note tree with inline `+`, and Anytype-style Collections (`Databases`, `Code Snippets`, `Objects`, `Calendar`, `Spatial Canvas`).
  - Zero-jitter hover-only Notion/AppFlowy block gutter, hover-revealed page header, Toggle Headings (`▸ / ▾`), TeXpile click-to-edit LaTeX cards, massCode Code Snippet blocks & Studio (`KnowledgeTab::Snippets`), NSM callouts, and inline properties.
  - Underneath: Obsidian local Markdown vaults, single-pane Live Preview, `[[wikilinks]]`, `![[Note#Heading]]` transclusion cards, clickable checkboxes, Lydie Unlinked Mentions, and an interactive 1-hop Local Mini-Graph.
- **Serverless P2P Collab (`src/engine/collab.rs`, `src/engine/collab_lan.rs`):** Deterministic Lamport CRDT with zero-server `notesys://collab/<ip>:<port>#<pin>` share tickets and portable BYO-Cloud CRDT delta files.
- **Safety & Observability:** Zero production `.unwrap()` calls in `src/engine/wordcraft.rs` and `crates/notesys-*`; `// SAFETY:` invariants on Win32/FFI `unsafe` blocks; structured leveled logging (`src/logging.rs`, `NOTESYS_LOG=off|error|warn|info|debug`).

## Design & CI Invariants

- **4 px Grid & Concentricity:** All UI margins, gaps, and corner radii stay on the 4 px grid (`src/ui/grid.rs`).
- **Color Budget & WCAG AA:** Enforced by `cargo test design_check` (`Color32::from_rgb*` ceiling tightened to `<= 210`).
- **Reduced Motion:** Every spring and transition honors `src/ui/motion.rs::reduced(ctx)` with zero idle GPU burn when settled.
- **Build & Dependency Updates:**
  - Build & verify: `.\scripts\build_v38.ps1`
  - Safe dependency & third-party update (`winget` + `pip` + `npm` + `cargo`): `.\scripts\update_deps.ps1`
  - Source audit: `python tools/audit_v38_stack.py`
