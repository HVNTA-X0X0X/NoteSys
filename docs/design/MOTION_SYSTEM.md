# NoteSys Native Motion Architecture

Centralized in `crates/notesys-design-system/src/motion.rs` and consumed by `src/ui/motion.rs`.

## Architecture
- **Analytical closed-form springs** (`SpringState::step`): exact underdamped, critically damped, and overdamped ODE solutions — frame-rate independent (30–240 Hz), interruption-safe (preserves velocity on mid-flight retargeting), and zero sub-stepping.
- **Timing vocabulary (Section 19)**: `PRESS_S` (80 ms), `SMALL_S` (130 ms), `MENU_S` (180 ms), `TRANSITION_S` (240 ms), `PANEL_S` (300 ms); `exit_duration` runs 20% faster than entrances; `stagger_delay` caps list stagger at 12 rows (30 ms/row).
- **Zero idle frame loops**: `SpringState::step` and `NotesyMotion::step` return `bool` (`still_animating`), allowing both Egui and Iced/WGPU (`FrameScheduler`) to stop requesting repaints the instant transitions settle.
- **Accessibility & restraint**: `MotionPreference::{Full, Reduced, Off}` honors OS reduced-motion settings; `begin_theme_switch` / `theme_switching` suppresses transition flashes during theme changes; `tooltip_delay_s` waits 450 ms for the first tooltip and opens subsequent tooltips immediately while warm.
- **Frequency of use**: Ink strokes, typing, erasing, undo, and tool switching bypass decorative animations entirely.
