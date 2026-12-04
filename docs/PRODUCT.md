# NoteSys — Product Specification (Local Design Intelligence)

**Identity:** NoteSys — *Get things done. For real.*

## Intended Users & Primary Workflows
- Students, researchers, and technical professionals working across fixed-page handwritten notebooks, rich-text documents, annotated PDFs, infinite whiteboards, and local Markdown vaults.
- Five integrated flagship workflows (shared engines, zero duplicate subsystems):
  1. **Lecture capture:** Fixed-page notebooks + hardware stylus + Smart Ink (`src/engine/smart_ink.rs`) + audio-linked strokes + recognition + FSRS active recall (`src/model/library.rs`).
  2. **Textbook to exam:** PDF annotation + `SourceAnchor` provenance (`src/engine/provenance.rs`) + spatial knowledge cards + FSRS scheduling + Freenotes study layers (`src/model/layers.rs`).
  3. **Academic management:** Quick capture + daily Markdown notes + schema-bearing supertags (`SupertagSchema`) + relational databases & Bases views + Skykeep local library integration.
  4. **Research to writing:** Unified local search + `SourceAnchor` evidence + `ResearchBoard` synthesis (`synthesize_to_markdown`) + cycle-safe block transclusion + LaTeX equations.
  5. **Multiple representations:** Portable local Markdown vaults + spatial boards + editable vector paths + coordinated Slidshift/Typogram presentation layouts (`crates/notesys-design-system`).

## Non-Negotiable Architecture Rules
- 100% native Rust application logic and UI (no Electron, WebView2, HTML/CSS/JS app shells).
- Fully offline-first; existing `.notesysnote` documents, settings, and local Markdown vaults preserved.
- GUI-independent engines (`notesys-core`, `notesys-design-system`, `notesys-renderer`) cleanly separated for incremental Iced + WGPU migration.
