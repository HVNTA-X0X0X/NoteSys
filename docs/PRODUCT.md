# NoteSys — Product Specification

**Identity:** NoteSys — *The future of notetaking. Native, fast, and 100% yours.*

## Intended Users & Primary Workflows
- Students, researchers, and builders working across fixed-page handwritten notebooks, Word-familiar rich-text documents, annotated PDFs, infinite whiteboards, and local Markdown vaults.
- Five integrated flagship workflows powered by shared Rust engines:
  1. **Lecture capture:** Fixed-page notebooks + Wacom/Windows Ink stylus + Smart Ink (`src/engine/smart_ink.rs`) + audio-linked strokes + offline OCR + FSRS v4 active recall (`src/model/library.rs`).
  2. **Textbook to exam:** PDF annotation + `SourceAnchor` provenance (`src/engine/provenance.rs`) + study layers (`src/model/layers.rs`) + image occlusion + Focus Flight sessions (`src/ui/flight.rs`).
  3. **Academic & personal knowledge:** Quick Capture (`Ctrl+Shift+N`) + daily Markdown notes + schema-bearing supertags + relational databases, Bases views, and local Obsidian-compatible vaults.
  4. **Research to writing:** Unified local search + `SourceAnchor` evidence + `ResearchBoard` synthesis (`synthesize_to_markdown`) + cycle-safe block transclusion + LaTeX equations.
  5. **Multiple representations:** Portable local Markdown vaults, Edgeless spatial canvases, visual tile boards, and editable vector ink exported cleanly to PDF, DOCX, Markdown, SVG, and PNG.

## Non-Negotiable Architecture Rules
- 100% native Rust application logic and UI (`eframe`/`egui` + WGPU primary backend)—no Electron, WebView2, or HTML/JS desktop shells.
- 100% offline-first and zero AI services; `.notesysnote` / `.notes` archives, settings, and local Markdown vaults stay completely under user control.
- Modular workspace crates (`notesys-core`, `notesys-design-system`, `notesys-renderer`, `notesys-text`, `notesys-print`, `apex-ocr-core`) keep rendering, layout, and tokens cleanly decoupled.

## NoteSys v0.6.0 Highlights
- 65% Notion / 35% Obsidian Knowledge workspace with primary block canvas, Toggle Headings, collapsible Markdown headings, and collapsible vault sub-note trees.
- Native GoodNotes 6 `.goodnotes` → `.notesysnote` conversion including editable strokes, highlights, shapes, text boxes, images, and multi-PDF page graphs.
- Seamless 3D Folder Peek, Apple Finder Miller Columns + Inspector + Path Bar, folder name/color editing, move-anywhere with cycle prevention, and background folder ZIP export.
