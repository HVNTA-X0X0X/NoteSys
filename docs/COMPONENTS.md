# NoteSys Component Specification (Fudge Local Reference)

All shared controls derive geometry, colour, and motion from `crates/notesys-design-system/`.

| Component | Target Height / Hit Area | Token Source | Key Rules |
| --- | --- | --- | --- |
| Primary / Secondary Buttons | 32 px desktop / 44 px touch | `tokens::Density`, `tokens::SemanticPalette` | Subtle press feedback (60–100 ms); no bouncing routine buttons. |
| Switches & Sliders | 32 px row | `src/ui/widgets.rs`, `src/ui/liquid_glass.rs` | Liquid Glass lens scoped strictly to sliders & immediate-effect toggle switches. |
| Inputs & Text Fields | 32 px single-line | `tokens::radii::CONTROL`, `focus_ring` | Visible focus ring; horizontal error shake on validation failure (`motion::shake_offset`). |
| Tabs & Sidebar Nav | 34 px comfortable / 28 px compact | `tokens::Density::row_height_px` | Consistent `sidebar_nav_item` across all sections (Library, Knowledge, Studio, Productivity Suite, Utilities). |
| Menus & Popovers | 150–200 ms entrance | `motion::timing::MENU_S`, `radii::PANEL` | Exits 20% faster (`exit_duration`); anchor near trigger; never clip viewport edges. |
| Toolbars | Compact, canvas-first | `tokens::icon_size::TOOLBAR` (18–20 px) | Document canvas remains dominant; Studio decoration never leaks into writing toolbars. |
| Document Thumbnails | Uniform grid aspect | `numbers::middle_truncate` | Preserve `.notesysnote` / `.pdf` / `.md` extensions on truncation; cap title lines. |
| Progress Indicators | 4–6 px bar / truthful spinner | `tokens::SemanticPalette::accent` | Only truthful progress (Doherty Threshold > 400 ms); never fabricate progress. |
