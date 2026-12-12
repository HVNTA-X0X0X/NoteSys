# NoteSys Anti-Slop & Visual Consistency Audit

Static codebase audit performed on `NoteSys v3.6` (`107,929` lines across `src/`).

## Verified Findings & Fixes Applied in This Overhaul
1. **Generic `IconKind::Sparkles` overuse (13 occurrences audited -> 13 fixed):**
   - `src/ui/icons.rs`: unknown action fallback changed from `IconKind::Sparkles` to `IconKind::Page`.
   - `src/ui/library_view.rs`: Studio sidebar item & command row changed from `Sparkles` to `Elements`.
   - `src/ui/settings.rs`: Handwriting Recognition (`Pen`), NoteSys About (`Page`), Auto-OCR (`Search`).
   - `src/ui/delphi_tools.rs`: Morse & NATO (`Translate`).
   - `src/ui/text_editor.rs`: Review (`Check`), Summarize (`List`).
   - `src/ui/toolbar_view.rs`: LaTeX equation (`Grid`), Math Assist (`Ruler`), Solve & Teach Me (`Check`), Recognize Page OCR (`Search`).
   - `src/ui/canvas/selection_tools.rs`: Render & Insert Equation (`Grid`).
2. **Sidebar alignment defect fixed:**
   - `src/ui/library_view.rs`: replaced raw unstyled `ui.button("Productivity Suite")` between `sidebar_nav_item` calls with a matching `sidebar_nav_item(ui, IconKind::Calendar, "Productivity Suite", ...)`.
3. **Placeholder / stub audit:**
   - Confirmed `0` `Lorem ipsum` strings, `0` `todo!()` / `unimplemented!()` macros, and `0` stale `Notebook AI` references across `src/`.
   - Added automated regression test `anti_slop_and_icon_semantics_guard` in `src/ui/design_check.rs`.

## Audited Technical Debt Remaining
- **Hard-coded `Color32::from_rgb*` literals:** `222` occurrences in `src/ui/` (`45` in `theme.rs`, `17` in `canvas/paper.rs`, `15` in `canvas/measurement_tools.rs`, `15` in `library_view.rs`, `14` in `preview.rs`, `12` in `text_editor.rs`, `11` in `onboarding.rs`, `10` in `splash.rs`, `8` in `orb.rs`, `7` in `settings.rs`). Paper/ink presets in `paper.rs` are legitimately theme-independent; remaining UI chrome literals should migrate to `notesys_design_system::tokens::SemanticPalette`.
- **Monolithic UI files (>1,000 lines):** 13 UI files exceed 1,000 lines (largest: `src/ui/state.rs` at 3,521 lines, `src/ui/toolbar_view.rs` at 3,471 lines, `src/ui/library_view.rs` at 2,520 lines). Splitting these into feature-scoped modules is required during Phase 3 (Iced migration).
