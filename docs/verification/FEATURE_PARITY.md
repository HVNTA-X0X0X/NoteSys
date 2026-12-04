# Feature Parity Matrix: v3.6 vs. v3.7.0-rc.8

| Area | v3.6 Baseline | v3.7.0-rc.8 Source | UI Integrated? | Verification Status |
| --- | --- | --- | --- | --- |
| Skykeep local SQLite | Notes & Contacts read/create/delete (body edits blocked) | Notes (rich-note sequential `Run` rebasing + attachment guard), Reminders (FK-safe create/toggle/delete), Calendar (FK-safe create/delete), Contacts (`contact_methods` join), Drive & Photos reads | Yes (`productivity.rs`) | Untested locally |
| Dataview & DataviewJS | Single-source `FROM`; basic `dv` | Boolean `FROM` + `FLATTEN`; non-recursive `DataArray` (`AP.*`), `dv.date`/`duration`/`func`, `[[Link]]` sources | Yes (`knowledge_vault.rs`) | Untested locally |
| Obsidian Plugins & Vault | Manual file picker; local egui bookmarks | `.obsidian/plugins` auto-discovery, **Safe Mode**, `.obsidian/bookmarks.json` sync, `block:` search, `metadataCache` shim | Yes (`knowledge_vault.rs`) | Untested locally |
| Notion Formulas | Basic Formula 2.0 subset | `reduce`, `flatMap`, 2-arg `sort`, `count`, `extract`, `capitalize`, `clamp`, `isSame`, extra currencies/date tokens | Yes (`database.rs`, `bases.rs`) | Untested locally |
| DelphiTools Utilities | 18 tools | 22 tools (+YAML/CSV/XML, URL Inspector, Markdown→HTML, CRC32/Gzip) + Image transforms + deeper PDF Preflight | Yes (`delphi_tools.rs`, `delphi_assets.rs`) | Untested locally |
| Smart Ink | Not present | Line detection, straighten baselines, insert space (layer-safe), mirror/rotate/restyle vectors, audio seek/replay | Yes (`toolbar_view.rs`) | Untested locally |
| Study Layers | Basic OCG layers | `LayerRole` presets (Questions/Answers/Explanation/Personal), Hide/Reveal Answers, Duplicate, Opacity % | Yes (`sidebar_view.rs`) | Untested locally |
| Active Recall (FSRS) | SM-2 only | FSRS v4 scheduler (`stability`, `difficulty`, `retrievability`, `lapses`, suspend) + SM-2 toggle | Yes (`study_view.rs`) | Untested locally |
| Provenance / Supertags / Transclusion | Basic `[[links]]` | `SourceAnchor`, `SupertagSchema` defaults & validation, cycle-safe `((uuid))` transclusion + Audit, `synthesize_to_markdown` | Yes (`blocks.rs`, `knowledge_vault.rs`) | Untested locally |
| Design System | Scattered theme helpers | `crates/notesys-design-system` bridged into `theme.rs`, `widgets.rs`, `motion.rs`, `design_check.rs` | Partial | Untested locally |
| Iced Shell Migration | Egui / Glow | Egui shell preserved; GUI-independent crates prepared | **Incomplete (Pending Cargo)** | Blocked |
| WGPU Renderer | Software/GL raster | `crates/notesys-renderer` tile/dirty/scheduler core; GPU backend pending | **Incomplete (Pending Cargo)** | Blocked |
| Dedicated Text Engine (`notesys-text`) | `richtext.rs` + Egui | Not yet extracted into Cosmic Text/Parley/Ropey crate | **Incomplete (Pending Cargo)** | Blocked |
| `.inkside` Import / Paste / Export | Not present | Full native `.inkside` parser → editable vector strokes, highlights, tables, `draw` diagrams + exporter | Yes (`library_view.rs`, `sheets.rs`, `transfer.rs`) | Untested locally |
| Split Screen Workspace | Fixed 50/50 read-only right pane (`>= 2` docs) | Resizable Side-by-Side / Top-Bottom split, same-doc & TextDoc+PDF split, click-to-focus, swap, **→ Send Excerpt** | Yes (`canvas/mod.rs`, `toolbar_view.rs`) | Untested locally |
| Collaborative Ink CRDT (CollaNote) | Not present | Lamport `CollabDoc` / `CollabOp` deterministic merge + author visibility filter (`src/engine/collab.rs`) | Core engine ready | Untested locally |
| Cloze & Image Occlusion + Concept Tree | SM-2 / FSRS cards | `parse_cloze_cards`, `OcclusionMask`, `ConceptTree::generate_flashcards`, `unified_archive_search` | Partial (`study_view.rs`) | Untested locally |
| Freenotes Focus Flight Mode | Simple 25m timer | 12 global airports, Haversine km, seat/intent boarding pass, floating HUD, Flight Passport | Yes (`flight.rs`, `main.rs`) | Untested locally |
| CraftApps Rebrand + Auto-Updater | Static 5 Craft editors | Document / Table / Present / Magazine / Software / Reader + non-blocking GitHub Releases + SHA-256 auto-updater | Yes (`craft_updater.rs`, `craft_suite.rs`) | Untested locally |
| Obsidian ↔ Notion Interlaced Knowledge | Separate tabs | Live Obsidian Vault → Notion Relational Database sync + `Ctrl+K` Global Command Palette | Yes (`knowledge.rs`, `database.rs`, `command_palette.rs`) | Untested locally |
| Interactive Draggable Notesy | Fixed corner, 30 FPS idle burn | Freely draggable with throw/bounce physics, quick-action menu, 0 FPS idle CPU | Yes (`notesy.rs`) | Untested locally |
| Upscayl Auto & On-Demand Image Upscaling | Not present | External `upscayl-ncnn` Vulkan CLI (7 models + installer) + native Lanczos3+unsharp fallback + `auto_upscale_images` | Yes (`upscayl.rs`, `delphi_assets.rs`, `settings.rs`) | Untested locally |
| Vaultite Knowledge + Zotero/BibTeX + Drafts Capture | Separate Obsidian/Notion tabs | Bundles (`Standard`/`Zen`/`Research`/`Life OS`), structured search ops, line diff/history, rename+link rewrite, BibTeX/Zotero, People CRM, `Ctrl+Shift+N` Drafts router | Yes (`vaultite.rs`, `knowledge.rs`, `drafts_capture.rs`) | Untested locally |
| Studio Magazine & Software Native Fallbacks | DLL-only editors | Native Magazine (multi-column + bleed) & Software (artboard + grid) panels alongside full bundled Rust Craft engines | Yes (`craft_suite.rs`, `studio_editors.rs`) | Untested locally |
