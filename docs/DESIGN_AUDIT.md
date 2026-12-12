# NoteSys Automated Design Audit (Impeccable & Unslop)

Local Rust audit checks executed via `src/ui/design_check.rs`:
1. `the_soft_icon_set_matches_the_original_set`: verifies 1:1 icon parity between `assets/icons/` and `assets/icons_soft/`.
2. `every_icon_is_drawn_to_the_family_rules`: enforces 24×24 viewBox, `#000` single-mask stroke, round caps/joins, and family stroke weights (`1.6`/`1.7`/`1.2`), rejecting gradients, embedded images, and inline styles.
3. `notebook_ai_completely_excised`: ensures removed legacy files stay deleted.
4. `anti_slop_and_icon_semantics_guard`: blocks `unwrap_or(IconKind::Sparkles)`, `Lorem ipsum`, `todo!()`, and `unimplemented!()` across `src/ui/`.
5. `impeccable_design_system_contrast_and_color_budget`: asserts WCAG 2.1 AA contrast across all 5 `ThemeMode` palettes and enforces a non-regressing ceiling (`<= 222`) on legacy `Color32::from_rgb*` literals in `src/ui/`.
