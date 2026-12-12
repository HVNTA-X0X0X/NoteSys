# Known Limitations (`v0.6.0`)

1. **Windows Hardware & Release Verification Required:** This archive was assembled in an offline Linux sandbox without `rustc 1.92` or Windows stylus hardware. Locked Cargo checks, Clippy, unit/integration tests, release benchmarks, and Wacom AES 2.0 stylus verification must be run on Windows before tagging a stable release.
2. **Obsidian Plugin Surface:** Sandboxed QuickJS (`src/engine/knowledge_js.rs`) supports `Plugin`, `Notice`, `TFile`, `TFolder`, `Events`, `Component`, `Modal`, `Setting`, `metadataCache`, `vault.read`/`cachedRead`, `registerBasesView`, and editor draft proposals. Browser DOM, Electron/Node.js APIs, and persistent third-party plugin views are not supported.
3. **Notion & Dataview Subset:** Core Notion blocks, databases, rollups, relations, and Formula 2.0 expressions are supported offline; unlisted block types and Dataview APIs remain open.
4. **Optional Video Playback:** Inline video blocks require `ffmpeg` on `PATH` or beside `NoteSys.exe`.
