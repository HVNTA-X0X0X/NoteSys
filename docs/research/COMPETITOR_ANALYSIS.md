# Competitor Analysis & 34-Application Master Capability Ledger

> **Offline Execution Policy (Offline Spec Sections 1, 14.1, 18):**
> External websites and Firecrawl were unavailable in this offline sandbox. Per the Offline Design & Competitor Specification, competitor capability descriptions are treated as design orientation, while **every NoteSys capability below is tracked honestly across the 9-stage verification model** without fabricating external reviews, user quotes, or unexecuted benchmark numbers.

## Verified Local Repository Reference: Skykeep 0.1.47 (`Skykeep-0.1.47.zip`)
- **Inspected files:** `Cargo.toml`, `ARCHITECTURE.md`, `crates/quince-core/src/{schema,notes,reminders,calendar,contacts}.rs`, `crates/quince-icloud/src/ckdocument.rs`.
- **Patterns adopted in NoteSys (`src/ui/skykeep_sqlite.rs`, `src/ui/productivity.rs`):** `STRICT` SQLite schema + foreign-key compliance (`calendars`, `reminder_lists`), sequential `ckdocument::Run` rebasing with read-only `attachment` overlap protection, `contact_methods` join, reminder completion toggles, and `drive_items`/`photos` reads — all behind NoteSys's 100% native Rust UI (no Tauri/WebView shell).

## 34-Application Consolidated Capability Ledger (CAP-01 .. CAP-34)

| ID | Primary Reference | Shared Engine Owner | Existing / New Code | Acceptance Test / Target | Status |
| --- | --- | --- | --- | --- | --- |
| CAP-01 | Goodnotes | Document core | `src/model/{document,nsn,archive,pageops}.rs` | Create/reorder/export multi-page `.notesysnote` | Partial (Existing; local test pending) |
| CAP-02 | Notability | Timeline & audio | `src/engine/{audio,smart_ink}.rs` | `smart_ink::tests::supports_concepts_vector_transforms_and_notability_audio_seek` | Implemented / Unverified |
| CAP-03 | MyScript / Nebo | Recognition | `src/engine/{mathink,recognition}.rs`, `crates/apex-ocr-core` | Handwritten math & OCR local recognition | Partial (Hardware/model verification pending) |
| CAP-04 | Samsung Notes | Ink | `src/engine/{pen,pen_native_core,input}.rs` | Zero-alloc prediction + Windows `WM_POINTER` eraser/barrel | Partial (Windows stylus hardware pending) |
| CAP-05 | Noteshelf | Resources & Studio | `src/model/{templates,custom_templates}.rs`, `crates/notesys-design-system/src/resources.rs` | `resources::tests::deduplicates_imports_and_sorts_favorites_and_recents_first` | Implemented / Unverified |
| CAP-06 | CollaNote | Storage & sync | `src/cloud/merge.rs` | Multi-editor concurrent stroke CRDT / LAN sync | Partial (3-way notebook merge exists; live stroke CRDT pending) |
| CAP-07 | Freenotes | Document core | `src/model/layers.rs` | `layers::tests::study_layer_preset_hides_and_reveals_answers_non_destructively` | Implemented / Unverified |
| CAP-08 | Notewise | Ink | `src/engine/smart_ink.rs` | `smart_ink::tests::detects_lines_inserts_vertical_space_and_straightens_baseline` | Implemented / Unverified |
| CAP-09 | Flexcil | PDF & provenance | `src/engine/provenance.rs`, `src/engine/pdf_io.rs` | `SourceAnchor` + PDF split-view extraction | Partial (Engine implemented; split-gesture UI pending) |
| CAP-10 | LiquidText | PDF & provenance | `src/engine/provenance.rs` | `SourceAnchor::is_stale` + multi-doc excerpt anchors | Partial (Engine implemented; workspace UI pending) |
| CAP-11 | MarginNote | Learning + provenance | `src/engine/provenance.rs`, `src/model/library.rs` | Concept cards + source-linked FSRS cards | Partial (Engine implemented; auto-mind-map UI pending) |
| CAP-12 | Xournal++ | Vector geometry | `src/engine/{latex_svg,measure,snap,pdf_io}.rs` | Editable LaTeX + vector PDF annotations | Partial (Existing; Xournal++ `.xopp` import pending) |
| CAP-13 | Concepts | Vector geometry | `src/engine/smart_ink.rs`, `src/model/shapes.rs` | `scale_strokes_about`, `rotate_strokes_about`, `mirror_strokes_x`, `restyle_strokes` | Implemented / Unverified |
| CAP-14 | Apple Freeform | Spatial workspace | `src/model/{document,connectors}.rs`, `src/ui/knowledge_canvas.rs` | Infinite whiteboard + connectors + sticky notes | Partial (Existing; presentation frames pending) |
| CAP-15 | Rnote | Ink | `src/engine/{pen,input,smoothing_core}.rs` | Allocation-free prediction/input hot paths | Partial (Rnote local source not attached; own hot paths optimized) |
| CAP-16 | Microsoft OneNote | Document core | `src/model/ink.rs` (`TextBox`), `src/ui/canvas/textbox.rs` | Free-positioned text containers beside ink | Partial (Existing) |
| CAP-17 | Apple Notes | Capture & search | `src/ui/library_view.rs` (`QuickNote`), `src/ui/skykeep_sqlite.rs` | Instant QuickNote + Skykeep 0.1.47 local note parity | Partial (Global OS hotkey pending) |
| CAP-18 | Craft | Text & blocks | `src/ui/blocks.rs`, `crates/notesys-design-system/src/layouts.rs` | Rich page blocks + coordinated Slidshift/Typogram presets | Partial (Engine implemented; UI binding pending) |
| CAP-19 | Bear | Text & blocks | `src/ui/{knowledge_vault,knowledge_reading}.rs`, `src/engine/markup_io.rs` | Source/reading Markdown modes & round-trip preservation | Partial (Typewriter scroll pending) |
| CAP-20 | UpNote | App navigation | `src/ui/{library_view,sidebar_view}.rs` | Folders, favourites, pinned, recents, trash | Partial (Existing) |
| CAP-21 | Notion | Properties & queries | `src/ui/database.rs`, `src/engine/formula.rs` | Views, nested filters, templates, Formula 2.0 functions | Implemented / Unverified |
| CAP-22 | Obsidian | Knowledge relationships | `src/engine/{vault,vault_search,mounted_vault,bases,dataview,knowledge_js}.rs` | Vault search (`block:`), plugins + Safe Mode, `.obsidian/bookmarks.json`, Bases/DataviewJS | Implemented / Unverified |
| CAP-23 | Logseq | Knowledge relationships | `src/ui/knowledge_vault.rs` (`daily_note`), `src/engine/provenance.rs` | Daily notes + stable block IDs + references | Partial (Block outdent/indent outliner UI pending) |
| CAP-24 | Anytype | Properties & queries | `src/engine/provenance.rs` (`SupertagSchema`) | Persistent object types (`course`, `book`, `assignment`, `meeting`) | Partial (Engine implemented; object browser UI pending) |
| CAP-25 | Capacities | Properties & queries | `src/engine/provenance.rs`, `src/ui/knowledge.rs` | Typed property collections & backlink context | Partial |
| CAP-26 | AFFiNE | Spatial workspace | `src/ui/{blocks,knowledge_canvas}.rs`, `src/engine/provenance.rs` | Shared `KnowledgeCard` + `BoardCardPlacement` separation | Partial (Model implemented; live dual-view sync pending) |
| CAP-27 | SiYuan | Knowledge relationships | `src/engine/provenance.rs`, `src/model/document.rs` | `provenance::tests::transclusion_resolves_embeds_and_catches_cycles_and_missing_refs` | Implemented / Unverified |
| CAP-28 | Tana | Properties & queries | `src/engine/provenance.rs` | `provenance::tests::supertag_defaults_inheritance_and_validation_work` | Implemented / Unverified |
| CAP-29 | RemNote | Learning | `src/model/library.rs`, `src/ui/study_view.rs` | `library::fsrs_tests::fsrs_scheduler_grows_stability_handles_lapses_and_detects_source_edits` | Implemented / Unverified |
| CAP-30 | Supernotes | Spatial workspace | `src/engine/provenance.rs` (`KnowledgeCard`) | Atomic reusable knowledge cards with tags & sources | Implemented / Unverified |
| CAP-31 | Heptabase | Spatial workspace | `src/engine/provenance.rs` (`BoardCardPlacement`) | One card placed across multiple boards | Partial (Model implemented; multi-board UI pending) |
| CAP-32 | Scrintal | Spatial workspace | `src/engine/provenance.rs` (`synthesize_to_markdown`) | `provenance::tests::research_synthesis_preserves_provenance_citations` | Implemented / Unverified |
| CAP-33 | Joplin | Storage & sync | `src/model/{archive,backup,recovery}.rs`, `src/cloud/` | Atomic saves, portable backups, encryption, conflict copies | Partial (Existing) |
| CAP-34 | Evernote | Capture & search | `src/engine/{search,vault_search,formats}.rs`, `crates/apex-ocr-core` | Unified search across notes, PDFs, blocks, and OCR spans | Partial (Existing) |
