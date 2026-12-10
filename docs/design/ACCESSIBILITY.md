# NoteSys Accessibility & Input Adaptability

## Implemented Guarantees
- **WCAG 2.1 contrast verification**: `crates/notesys-design-system/src/tokens.rs` includes unit tests asserting WCAG AA (>= 4.5:1) for primary and secondary text across all 5 theme modes (`Light`, `DarkSoftGrey`, `DarkAmoled`, `DarkMidnight`, `HighContrast`) and WCAG AAA (>= 7.0:1) for `HighContrast`.
- **Input adaptability**: Native Windows stylus (`WM_POINTER` / pen tilt / barrel / eraser), touch palm rejection (`src/engine/input.rs`, `src/engine/pen.rs`), mouse, keyboard shortcuts, and left-handed page panel mode (`src/appearance.rs`).
- **Density & scaling**: UI scaling 85%–150%, `Density::{Compact, Comfortable, Touch}` hit-target floors (28 / 32 / 44 logical px), and `MotionPreference::{Full, Reduced, Off}`.

## Remaining Work (Blocked / Untested in Sandbox)
- Windows UI Automation / AccessKit tree audit across every screen (requires live Windows desktop + Narrator/NVDA testing).
- Screen-reader announcements for Iced shell widgets once migrated.
- Visual verification at 100%, 125%, 150%, and 200% DPI scaling across light, dark, and high-contrast themes.
