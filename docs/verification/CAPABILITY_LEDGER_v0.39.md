# NoteSys v0.39 — Complete Non-AI Capability Ledger

**Baseline:** NoteSys v3.8.5 → **v0.39**  
**Architecture:** Rust + `egui`/`eframe` + `egui-wgpu` default (automatic Glow fallback)  
**Exclusions preserved:** Zero Iced · Zero AI/ML · Zero Skykeep / Productivity / CRM

| Area | Implemented in v0.39 | Primary Files |
|---|---|---|
| **C001 Renderer** | `DirtyRegionTracker` wired into `InkCache`; `egui-wgpu` default + Glow fallback; local `scripts/upgrade_egui_034.ps1` prepared for online `0.31 → 0.34+` upgrade | `Cargo.toml`, `src/main.rs`, `src/ui/canvas/ink_layer.rs`, `scripts/upgrade_egui_034.ps1` |
| **C002 Delta Undo & Time Machine** | Compact deltas for `PushStroke`, `RemoveStrokes`, `ReplaceStrokes`, `UpsertTextBox`, `UpsertImage`, `UpsertShape`; Visual Document Time Machine modal (`Ctrl+K`) restoring single objects | `src/engine/undo.rs`, `src/ui/time_machine.rs` |
| **C003 Fault-Injection & Backup Preview** | Bounded `restore_library` (2 GiB cap + atomic writes), `preview_backup` validation before overwrite, fault-injection unit tests | `src/model/backup.rs`, `src/ui/state.rs` |
| **C004 Keybinding Remapper** | Customizable `KeybindingMap` with live conflict detection & JSON persistence (`Ctrl+K` → Keyboard Shortcuts) | `src/model/keybindings.rs`, `src/ui/advanced_modals.rs` |
| **C005 Interactive Smart Ink & Reformat** | Draggable Insert/Remove Vertical Space canvas divider, A4↔A5/Letter Page Reformat with live Overflow Preview, geometric word clustering & paragraph reflow | `src/ui/canvas/reshape.rs`, `src/model/pageops.rs`, `src/ui/advanced_modals.rs` |
| **C006 Canvas Rotation & Control Nodes** | Reversible `view_rotation_deg` + HUD pill; interactive Gaussian stroke control-point node editor (`show_stroke_control_nodes`) | `src/ui/canvas/reshape.rs`, `src/ui/state.rs` |
| **C008 Pagination, Footnotes & Styles** | Incremental dirty-page paginator (widows/orphans/keep-with-next), stable-ID auto-renumbering `StructuredFootnote`, cycle-safe `NamedParagraphStyle` inheritance | `src/engine/pagination.rs` |
| **C009 Byte-Preserving Markdown** | Exact UTF-8 byte-range span indexer & targeted byte-slice patcher keeping frontmatter/comments/unknown syntax untouched | `src/engine/md_live.rs` |
| **C010 Unified Typed Clipboard** | Versioned `TypedClipboardBundle` (`NOTESYS_CLIP_V1:`) carrying mixed ink, shapes, blocks, equations, images, and plain-text fallback | `src/engine/typed_clipboard.rs` |
| **C011 Audio Waveform & Typed Timestamps** | Live clickable `AudioEngine::waveform_peaks` scrubber in audio bar + `audio_clip_id`/`audio_offset_ms` on `TextBox` | `src/engine/audio.rs`, `src/model/ink.rs`, `src/ui/toolbar_view.rs`, `src/ui/canvas/tools.rs` |
| **C012 Occlusion Editor & Rubric Builder** | Interactive rectangle-drawing Image Occlusion mask editor + manual multi-step Rubric Exam card builder (`Ctrl+K`) | `src/ui/advanced_modals.rs` |
| **C013 Multi-Doc Collapse-to-Compare** | Side-by-side open PDF/note passage filter with view-only collapse of irrelevant pages + jump-to-page (`Ctrl+K`) | `src/ui/advanced_modals.rs` |
| **C015 & C018 Live Board Projections** | Two-way `LiveBoardProjection` + `write_through_live_projection` syncing board edits directly to canonical `PageBlock`s | `src/ui/knowledge_canvas.rs` |
| **C019 Global Hotkey & Web Clipper** | Windows system-wide `Ctrl+Alt+N` (`RegisterHotKey`) waking Drafts Capture + offline sanitized `web_clipper.rs` with SHA-256 attachment deduplication | `src/engine/global_hotkey.rs`, `src/engine/web_clipper.rs`, `src/ui/advanced_modals.rs` |
| **C020 LAN Peer-to-Peer CRDT** | `LanCollabSession` TCP host/join transport with PIN auth streaming `CollabOp` batches into `CollabDoc` (`Ctrl+K`) | `src/engine/collab_lan.rs`, `src/ui/advanced_modals.rs` |
| **C022 Graphical Music & Chem Canvas** | Graphical 5-line Music Staff (clef, noteheads, stems, accidentals) & 2D Chemistry Molecule bond diagrams rendered directly on canvas pages | `src/model/document.rs`, `src/ui/canvas/viewport.rs`, `src/ui/notation_sheet.rs` |
| **C023 Interactive Smart Paper Fields** | Clickable `SmartPaperField` (`Checkbox`, `TextInput`, `DateField`, `StudyTimer`) on pages (`Ctrl+K`) | `src/model/document.rs`, `src/ui/canvas/viewport.rs` |
| **Deeper Perf & Security** | Lazy streaming `AssetMap` backing, zero-polling Windows `FindFirstChangeNotificationW` single-instance watcher, native VFW + async webcam capture, SHA-256 download pinning (`upscayl.rs` & `apex-ocr-core`) | `src/model/archive.rs`, `src/single_instance.rs`, `src/engine/webcam.rs`, `src/engine/upscayl.rs`, `crates/apex-ocr-core/src/models.rs` |

## v0.39 Performance Optimization Pass
- Software ink rasterizer: inline `wrote_any` tracking (zero 1 MiB alpha scan), chunked flat writes, hoisted blend constants (`src/engine/inkraster.rs`)
- Background tile worker: Rayon parallel `ColorImage` prep (`src/engine/inkcache.rs`)
- Stylus smoothing & width: hoisted Catmull-Rom invariants, zero-trig algebraic Calligraphy width, short-circuited tilt/velocity (`src/engine/smoothing_core.rs`)
- Vector tessellator: single exact reserve, compile-time `DISC_SIN_COS` LUT, fused single-pass translate (`src/engine/smoothing.rs`)
- Graphite brush rasterizer: hardware `sqrt`, incremental `dx`/`px_mm`, chunked RGBA writes (`src/engine/graphite.rs`)
- Eraser & Quadtree: single union-AABB query, per-segment AABB reject, inline `SmallVec` quadtree buckets (`src/engine/eraser.rs`, `src/engine/spatial.rs`)
- Search & UI: pre-parsed `fuzzy.rs` query terms + ASCII fast path, Rayon parallel multi-notebook search (`src/engine/search.rs`), memoized library filtering/sorting (`src/ui/library_view.rs`), reusable `vis_stroke_scratch` (`src/ui/canvas/viewport.rs`), `FxHashMap` & `sort_unstable` across hot paths.

## Release Plan Fixes Applied (P0 + Balanced P1)
- **P0 Build & Versioning:** Fixed `reshape.rs` borrow error, `advanced_modals.rs` `FontId` import, `ink_layer.rs` dead `take_rects()`, `notesys-core` `smallvec` + canonical `engine::notation`, MSRV `1.92`, single-source version reading across `tools/audit_v38_stack.py`, `scripts/build_v38.ps1`, `installer/NoteSys.iss`, and `.github/workflows/windows.yml`.
- **P0 Single-Writer Saves & Staged Restore:** Serialized manual (`Ctrl+S` async + live `Saving… / Saved / Save failed · Retry` pill) and blocking saves through `Saver`, revision-guarded dirty clearing, page-0-only thumbnails with zero-clone asset borrowing for rich/PDF covers, and 2-phase staged rollback-safe `restore_library_into`.
- **P1 Pen-Up & Zoom (Middle Ground):** `Slot::Updating` + 2.5 ms / 6-tile frame-wide upload budget prevents pen-up CPU vector fallback spikes; `140`-tile standard / `60`-tile low-power cache cap (`SETTLE_SECS=0.045`, `TAIL_REBUILD=14`); ~12% logarithmic zoom buckets during active gestures snapping to exact native DPI on settle.
- **P1 PDF-to-Search & Windows Polish:** Non-blocking first launch (`Onboarding::default().done = true`) with visible **Open PDF**, **New Note**, **Recent**, and dismissible **Profile / Tour** controls; `Ctrl+F` / `/` Library search focus; Rayon threshold raised to `>= 16` notebooks & `max_hits > 32`; `NOTESYS_TRACE_STARTUP=1` milestone logging + visibility watchdog; accessible `WidgetInfo::labeled` button metadata in `src/ui/icons.rs`.
