# Known Limitations (`v3.7.0-rc.1`)

1. **Iced GUI Shell & WGPU GPU Backend:** The active desktop UI still runs on Egui/Eframe + Glow. Completing the Iced shell, WGPU `RendererBackend`, and dedicated `notesys-text` (Cosmic Text / Parley / Ropey) crate requires resolving external crates via Cargo and testing interactively on Windows.
2. **Compilation & Test Execution Pending:** This archive was produced in an offline environment without `rustc`/`cargo`; locked compilation, Clippy, unit/integration tests, and benchmarks must be executed on Windows before promotion beyond `rc.1`.
3. **Skykeep Scope:** Local SQLite `library.db` reading and guarded local writes are implemented; live iCloud/CalDAV network sync remains owned by Skykeep itself (and note Skykeep's `GPL-3.0-only` license before considering static linking of `quince-*` crates).
4. **Obsidian Plugin Surface:** Sandboxed QuickJS supports `Plugin`, `Notice`, `TFile`, `TFolder`, `Events`, `Component`, `Modal`, `Setting`, `metadataCache`, `vault.read`/`cachedRead`, `registerBasesView`, and editor draft proposals; DOM/Electron/Node.js APIs and persistent plugin views remain unsupported.
5. **Visual, Performance & Stylus Hardware Gates:** Native screenshot regression, v3.6-vs-v3.7 release benchmarks, 30+ minute soak tests, installer upgrade tests, and Wacom AES 2.0 hardware tests remain unverified until run on Windows.
