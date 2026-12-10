> **Research Environment Notice (Sections 15 & 16 Compliance):**
> Firecrawl (`https://github.com/firecrawl/firecrawl`) and live outbound web fetching were unavailable in this offline sandbox. Per Sections 15, 16, and 29 ("If Firecrawl is unavailable, use permitted public research methods and report the limitation", "Document unavailable references instead of inventing observations"), **no external reviews, URLs, prevalence figures, or website observations have been fabricated**. Only verified local repository sources (`NoteSys v3.6`, `Skykeep-0.1.47.zip`, and bundled `deckcraft-0.19.1`) are cited below.

# Prioritized Product Opportunities (Actionable Next Milestones)

1. **Complete Phase 2 Engine Decoupling (`notesys-core`):** Move the remaining Egui-coupled adapter glue out of `src/engine/{pen,input,inkraster,smoothing}.rs` so 100% of handwriting and raster math compiles headless in `notesys-core`.
2. **Implement WGPU Backend for `crates/notesys-renderer`:** Benchmark Vello vs. Lyon + Kurbo on a 10,000-stroke notebook and wire `RendererBackend` into an `iced::widget::shader::Primitive` sharing Iced's single `wgpu::Device`.
3. **Build Dedicated `crates/notesys-text` Engine:** Integrate Ropey + Parley/Cosmic Text + Glyphon for incremental paragraph layout, BiDi/IME, tables, equations, and automatic pagination without full-document reflow per keystroke.
4. **Optional Native `quince-core` Embedding:** Once Cargo network resolution is available, evaluate embedding `Skykeep-0.1.47/crates/quince-core` (note: GPL-3.0-only license compatibility must be reviewed before static linking into NoteSys).
5. **Run Live Firecrawl Competitor Audit:** Execute Firecrawl against public issue trackers and release notes on a networked workstation to populate `USER_PAIN_POINTS.md` and `SOURCES.md` with dated, versioned URLs.
