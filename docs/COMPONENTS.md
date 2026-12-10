# NoteSys Component Specification (NSM UI)

All shared controls derive geometry, colour, and motion from `crates/notesys-design-system/` and `src/ui/nsm/mod.rs`.

| Component | Target Height / Hit Area | Token Source | Key Rules |
| --- | --- | --- | --- |
| Primary / Secondary Buttons | 32 px desktop / 44 px touch | `tokens::Density`, `tokens::SemanticPalette`, `nsm::tactile_button` | Tactile `0.97` spring press (`60–100 ms`), 1 px hairline rim, dark-mode top specular edge. |
| Switches & Sliders | 32 px row | `src/ui/widgets.rs`, `src/ui/glass_controls.rs` | Refractive Liquid Glass lens scoped strictly to sliders and immediate-effect switches. |
| Inputs & Text Fields | 32 px single-line | `tokens::radii::CONTROL`, `focus_ring`, `nsm::honest_field` | 1 px hairline border, visible focus ring, inline validation feedback. |
| Tabs & Sidebar Nav | 38 px library / 32 px strip | `nsm::board_nav_item`, `kokonut::smooth_tab` | Consistent 3 px active accent rail and tabular mono counters across Library, Knowledge, and Settings. |
| Menus & Popovers | 150–200 ms entrance | `motion::timing::MENU_S`, `radii::PANEL` | Exits 20–30% faster (`choreography::exit_s`); viewport-clamped; never clips screen edges. |
| Toolbars | Compact, canvas-first | `tokens::icon_size::TOOLBAR` (18–20 px) | The writing canvas stays dominant; chrome remains quiet and strictly on the 4 px grid. |
| Document Thumbnails | Uniform grid aspect | `numbers::middle_truncate` | Preserve `.notesysnote` / `.pdf` / `.md` extensions on truncation; cap title lines. |
| Progress Indicators | 4–6 px bar / truthful spinner | `tokens::SemanticPalette::accent`, `nsm::board_stage_bar` | Truthful engine state only (`ControlStatus`); never fabricate progress. |
