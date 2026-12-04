> **Research Environment Notice (Sections 15 & 16 Compliance):**
> Firecrawl (`https://github.com/firecrawl/firecrawl`) and live outbound web fetching were unavailable in this offline sandbox. Per Sections 15, 16, and 29 ("If Firecrawl is unavailable, use permitted public research methods and report the limitation", "Document unavailable references instead of inventing observations"), **no external reviews, URLs, prevalence figures, or website observations have been fabricated**. Only verified local repository sources (`NoteSys v3.6`, `Skykeep-0.1.47.zip`, and bundled `deckcraft-0.19.1`) are cited below.

# Feature Matrix (Verified Local Capabilities vs. Target Specification)

| Capability | NoteSys v3.7 (Current Source) | Skykeep 0.1.47 (Local Inspect) | External Competitors |
| --- | --- | --- | --- |
| Offline-first local storage | Yes (`.notesysnote`, Markdown vaults, local SQLite) | Yes (SQLite `library.db` + outbox) | Pending live verification |
| Native Rust GUI (No WebView) | Yes (Egui active; Iced/WGPU core crates started) | No (Tauri + React desktop shell) | Pending live verification |
| Windows stylus pressure/tilt/palm rejection | Yes (`pen_native_core.rs`, `pen.rs`, `input.rs`) | No | Pending live verification |
| PDF annotation & rendering | Yes (`hayro`, `lopdf`, `pdf_io.rs`) | No | Pending live verification |
| Markdown vault + Bases + Dataview/JS | Yes (`bases.rs`, `dataview.rs`, `knowledge_js.rs`) | No | Pending live verification |
| Notes / Reminders / Calendar / Contacts / Drive / Photos | Local SQLite & snapshot integration (`skykeep_sqlite.rs`) | Full iCloud + CalDAV sync engine (`quince-*`) | Pending live verification |
| Independent WGPU tile/dirty-rect renderer | Core architecture built (`crates/notesys-renderer`); GPU backend pending | No | Pending live verification |
