# Changelog

## [0.6.0] - 2026-12-11

### Added
- **Native GoodNotes 6 Importer (`src/migrate/goodnotes.rs`):** Pure-Rust Apple `bv41` LZ4 decompressor, `tpl\0` vector stroke decoder, `index.events.pb` multi-PDF LexoRank page ordering, snapped shapes, typed text boxes, placed images, and CRDT tombstone filtering converting `.goodnotes` files into verified `.notesysnote` archives.
- **3D Folder Peek (`src/ui/folder_3d_peek.rs`):** Single-mesh cubic Bézier S-curve backplate, 5 staggered pocket-contained notebook cards, supercritical zero-rebound close physics with 60 ms trailing flap close, and direct click-to-open from fanned cards.
- **Apple macOS Finder UI & Folder Management (`src/ui/library_finder.rs`):** Icons / List / Miller Columns view switcher, right-hand Preview/Inspector pane, clickable bottom Path Bar, Edit Folder Name & Color modal, Move Folder / Move Out to Parent with cycle prevention, and off-thread recursive folder ZIP export (`.notesysnote` or `.pdf`).
- **65% Notion / 35% Obsidian Knowledge & Collapsible Sections (`src/ui/knowledge.rs`, `src/ui/knowledge_embed.rs`, `src/ui/knowledge_reading.rs`, `src/ui/blocks.rs`):** Promoted the 23-block Notion canvas to the primary tab (`Notion | Live | Edit | Split | Reading`), added Notion Toggle Headings (`▸ / ▾`), collapsible Markdown heading sections, collapsible vault folder/sub-note trees, inline page properties, Obsidian callouts, striped Markdown tables, `![[Note#Heading]]` transclusion cards, and live interactive checkboxes.
- **Ink Engine Precision Upgrades (`src/engine/smoothing_core.rs`, `src/engine/smoothing.rs`):** Zero-overshoot Midpoint Quadratic Bézier feel (`WritingFeel::MidpointBezier`), O(1) incremental live vector streaming (`TAIL = 4`), explicit `single_dot` and `long_dot` capsule rendering, and strict IEEE-754 finiteness guards.
- **Text Document Zoom & Canvas Zoom Fix (`src/ui/canvas/viewport.rs`, `src/ui/text_editor.rs`):** Fixed cursor- and pinch-locked zoom on multi-page documents (eliminating downward drift from fixed inter-page gaps and stale `PanBounds`), and added `Ctrl+Wheel` / pinch zoom (`50%–200%`) + `Ctrl+0` reset in Text Documents.
- **Serverless P2P Share Tickets (`src/engine/collab_lan.rs`):** Added `notesys://collab/<ip>:<port>#<pin>` share tickets and portable BYO-Cloud CRDT delta file export/import.
- **Unified Dependency & Third-Party Updater (`scripts/update_deps.ps1`, `tools/sync_third_party.py`):** Safe updater orchestrating `winget`, `pip`, `npm`, and `cargo` with automatic `Cargo.lock` rollback and `THIRD_PARTY_NOTICES.md` synchronization.
- **Structured Leveled Logging (`src/logging.rs`):** Zero-dependency `NOTESYS_LOG` logger replacing raw startup `eprintln!` calls.

### Changed & Hardened
- **Pure WGPU (`glow` Removed):** Removed legacy OpenGL (`glow`) backend from `Cargo.toml`, `crates/notesys-setup/Cargo.toml`, `src/main.rs`, and `crates/notesys-setup/src/main.rs`.
- **Module Hygiene & Safety:** Renamed `step2b/c/d.rs` to `selection_tools.rs`, `measurement_tools.rs`, and `document_tools.rs`; split `library_finder.rs` and `knowledge_embed.rs`; eliminated all 15 production `.unwrap()` calls in `src/engine/wordcraft.rs`; added `// SAFETY:` comments to all undocumented production `unsafe` blocks; removed the stray scrollbar and legacy dark-box overlay on library folders; unified single-source `0.6.0` versioning across `Cargo.toml`, `src/brand.rs`, `notesys.rc`, `NoteSys.iss`, `AGENTS.md`, and `README.md`; tightened `design_check.rs` `Color32::from_rgb*` budget to `210`.

## [0.5.4] - 2026-12-09

### Fixed — opening PDFs and notebooks froze the whole app
- **Root cause: a re-entrant egui context lock (`src/ui/viewport.rs`).** On the first workspace frame after any open (sync or async), a context call ran inside another context closure while the pointer was over the page, and the UI thread deadlocked. The progressive opener itself was fine.
- **PDF texture thrash (`src/engine/pdf_view.rs`).** On-screen pages could be evicted and re-rendered every frame (pages blinking blank, a full core busy). Visible pages are now pinned per frame, cancelled renders are flagged, and the render queue is trimmed by distance.
- **Prefetch render/evict loop.** Prefetch no longer pushes out pages it just rendered (`prefetch_fits`).
- **Image texture thrash (`src/engine/asyncload.rs`, `src/ui/state.rs`, `src/ui/sidebar_view.rs`).** Images are decoded at a bounded size, cached, and the sidebar no longer decodes full-size originals for thumbnails.
- **Robustness:** the library writer can no longer wait forever (`saver.rs`); Export works right after an asynchronous open; the thumbnail rasterizer has a hard work limit (`archive.rs`).

### Fixed — other freezes and wasted work
- Printing and PDF / PNG / image export now render on a background thread with a progress toast instead of blocking the window (`src/ui/state.rs`). Only one export runs at a time.
- Broken images, corrupt PDF attachments and invalid LaTeX equations are no longer re-decoded or re-rasterized on every frame (`src/ui/blocks.rs`, `src/ui/wordcraft_panels.rs`).
- `print_pdf` initialises COM on its thread, as `ShellExecuteW` requires (`crates/notesys-print`).
- PDF texture byte accounting no longer uses an API newer than the declared MSRV (1.92).

### Changed — Focus Flight, more minimal
- One shared route header (codes, cities, dotted path, plane) across setup, boarding pass and the live map.
- Setup is a single clean column: route, swap, intent, duration presets with a suggested chip, goal, two toggles and a pinned "Choose seat" button. The overlapping card and the unclickable controls are fixed.
- Seat picker, boarding pass and touchdown use the same pinned full-width button; the split-flap banner, tear gesture, drifting clouds and duplicate city labels are gone.
- The live map and mini HUD both say "Pause" / "PAUSED" (no more "Hold" vs "Pause").
- Touchdown shows the goal and passport totals instead of an empty half screen.
- Seat map colours come from design tokens instead of hard-coded RGB.

### Changed — icons
- Every icon renders from the NoteSys icon pack; mismatched glyphs were redrawn (Laser, Accessories).

### Added — Flick Card in Settings
- The Settings overview shows a profile pass built on an exact Rust port of Kokonut UI **Flick Card** v2.0.0 by @dorianbaffier (MIT, kokonutui.com): the same spring (170 / 20), drag rate, release projection, flick speed, slop, velocity window, six-half-turn cap, lift, hover tilt with its CSS easing, seven edge slices, light band, shade, blurred floor shadow and seeded QR code, under a true 1100 px perspective. Click, drag or Enter/Space to turn it; reduced motion lands instantly. "Edit profile" replaces the old double-click.
- Physics: `FlickCardSim`, `FlickTilt`, `css_cubic_bezier` and `flick_qr_rows` in `notesys-design-system` (zero dependencies).

## [0.5.3] - 2026-12-06

### Fixed (Baseline & Reliability)
- Resolved baseline workspace compilation issues in `notesys-core` (`wordcraft` / `wordcraft_formats` module exports), `src/engine/docx.rs`, `src/engine/wordcraft.rs`, `src/engine/knowledge3.rs`, `src/ui/wordcraft_panels.rs`, `src/ui/knowledge.rs`, `src/ui/text_editor.rs`, `src/ui/canvas/step2b.rs`, `src/ui/settings.rs`, and `src/engine/formats.rs` (`.doc` binary fallback to `legacy_doc_to_plain_text`).
- Replaced crash-prone production `.unwrap()` / `.expect()` calls in `src/engine/wordcraft.rs`, `src/ui/wordcraft_panels.rs`, `src/engine/mathink.rs`, and `src/engine/strokefont.rs` with safe fallback handling.
- Hardened Windows atomic file writes (`src/model/archive.rs::write_atomically`) with short sharing-violation retry backoff (`15 ms` / `30 ms` / `60 ms`) against transient antivirus/indexer locks.
- Resolved `float_literal_f32_fallback` future-incompatibility warnings and unused import warnings.

### Performance & Smoothness
- **Cloud HTTP compression & rate limiting (`src/cloud/http.rs`):** Added `Accept-Encoding: gzip, deflate` with bounded `flate2` decompression (`256 MiB` safety cap) and `429` / `503` `Retry-After` backoff (capped at `5 s`, max 2 retries for idempotent requests).
- **Cloud metadata caching (`src/cloud/provider.rs`):** Added `ETag` / `If-None-Match` (`304 Not Modified`) list caching on `GoogleDrive` and `OneDrive`, invalidated on `upload` / `trash`.
- **Search debouncing (`src/perf.rs`, `src/ui/library_view.rs`, `src/ui/state.rs`, `src/ui/toolbar_view.rs`):** Added `SearchDebouncer` (150 ms settle window, instant clear/Enter) for library and in-document search without adding any latency to stylus/pen drawing, canvas pan/zoom, or typing.

### Security, Privacy & Data Hygiene
- **Vault & secret hygiene (`src/cloud/vault.rs`, `src/cloud/oauth.rs`, `src/cloud/cloudkit.rs`, `src/cloud/provider.rs`, `src/cloud/manager.rs`):** Zeroized plaintext secret buffers and `Token` values on `Drop`; redacted `Debug` output on `Vault`, `OAuthApp`, and `CloudKitConfig`; migrated/scrubbed user-entered `google.client_secret` and `cloudkit.api_token` out of plaintext `config.json` into the DPAPI-encrypted `Vault`; added best-effort RFC 7009 token revocation on Google sign-out.
- **Loopback auth hardening (`src/cloud/oauth.rs`, `src/cloud/cloudkit.rs`):** Added strict `Content-Security-Policy`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, and `Cache-Control: no-store` headers; HTML-escaped OAuth error output; enforced `Origin` checks on CloudKit `POST` requests.
- **File import & archive safety (`src/model/import_safety.rs`, `src/engine/formats.rs`, `src/engine/xopp.rs`, `src/model/backup.rs`):** Added shared `sanitize_archive_entry_path` (Zip Slip, UNC/drive, and Windows reserved device-name protection), `read_bounded` (anti-decompression-bomb reader), and `validate_import_file` / `validate_magic_bytes` (file size + signature checks for ZIP, PDF, PNG, JPEG, TIFF, BMP, GIF, WebP, GZIP, WAV, OLE2, and `<script>`-free SVG).
- **In-app privacy controls (`src/ui/cloud_page.rs`):** Added **Sign Out All & Clear Tokens** and **Clear Local Caches & Temp Files** buttons under Privacy & Local Data.

### Accessibility, Documentation & Packaging
- **Contrast verification (`crates/notesys-design-system/src/tokens.rs`):** Added automated WCAG AA contrast tests for composited `panel`, `toolbar`, and `surface_elevated` surfaces across all 5 theme modes.
- **Documentation & release:** Added `LICENSE` (MIT), `PRIVACY.md`, `THIRD_PARTY_NOTICES.md`, `CHANGELOG.md`, and updated `README.md`, `WINDOWS.md`, `AGENTS.md`, and version metadata to `0.5.3`.
