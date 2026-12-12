# NoteSys v0.6.0 Shipped Capability Matrix

Every row below corresponds to executable code shipped in this repository.

| Area | Shipped Implementation | Primary Source Modules |
| --- | --- | --- |
| Vector Ink & Canvas | Wacom/Windows Ink capture, EMA + Catmull-Rom smoothing, Quadtree culling, 512 px cached ink tiles, precision/whole-stroke/highlighter eraser, hold-to-snap shapes, flowchart connectors | `src/ui/canvas/`, `src/engine/{smoothing,inkraster,inkcache,eraser,gestures,spatial}.rs` |
| Graphite & Procreate Brushes | HB, 6B, Coloured, Crayon, Watercolour stamp engine + `.brush`/`.brushset` importer with notebook embedding | `src/engine/{graphite,procreate}.rs`, `src/model/brushes.rs` |
| PDF Annotation & Export | On-demand background PDF rendering (`hayro`), text layer extraction, outline & internal links, vector Bézier PDF export | `src/engine/{asyncload,pdf_view,pdf_io,pdf_text}.rs` |
| Rich Text Document Editor | Word-familiar 9-tab ribbon, per-character formatting, lists, tables, footnotes, find/replace, `.docx`/`.md`/`.html`/`.rtf`/`.txt` export | `src/ui/text_editor.rs`, `src/engine/{richtext,docx,styles}.rs` |
| Offline Knowledge & Vault | Local Markdown vault, Bases (table/list/cards/Kanban/map), Tasks queries, Dataview & QuickJS DataviewJS/plugin host, relational databases, link graph | `src/ui/{knowledge,knowledge_vault,database,blocks,links}.rs`, `src/engine/{vault,bases,dataview,formula,knowledge_js}.rs` |
| Knowledge 3.0 Views | 3D Universe, 3D Brain, Daily Journal, Edgeless Canvas, Visual Tile Boards | `src/ui/knowledge3.rs`, `src/engine/knowledge3.rs` |
| Study & Focus Flight | FSRS v4 + SM-2 flashcards, exam mode, recall tape, image occlusion, Focus Flight boarding pass & world map HUD | `src/ui/{study_view,flight}.rs`, `src/model/{library,layers}.rs` |
| Local OCR, Math & Audio | Offline `apex-ocr-core`, inline handwritten math assist, typed solver, WASAPI audio-synced ink, local TTS/STT | `crates/apex-ocr-core/`, `src/engine/{mathink,math,intelligence,audio,tts}.rs` |
| Security & Storage | Atomic incremental `.notes` / `.notesysnote` persistence, Argon2id + ChaCha20-Poly1305 password & master-lock encryption, recovery | `src/model/{archive,nsn,saver,lock,masterlock,recovery}.rs` |
| NSMinimal UI | True-black AMOLED & neutral Light tokens, 4 px concentric grid, analytical springs, 2-pane Settings, Command Palette, Quick Capture, Time Machine | `crates/notesys-design-system/`, `src/ui/{nsminimal,theme,surfaces,widgets,settings,command_palette,drafts_capture,time_machine}.rs` |
