# NoteSys v0.5.4 — Kokonut UI (`egui`/`wgpu`) Architecture

NoteSys is a pure-Rust native desktop application (`egui` + `wgpu`, zero webviews/JS/shadcn).
All UI components, spring physics, and motion choreography are modeled on **Kokonut UI** (`https://kokonutui.com/llms.txt` and `.md` docs) and Apple Human Interface Guidelines (HIG).

## Architecture
- **GUI-independent physics & state machines**:
  - `crates/notesys-design-system/src/tokens.rs` — typography, calm neutral palettes, concentric radii, hairline borders
  - `crates/notesys-design-system/src/kokonut.rs` — `SmoothTabState`, `DynamicTextState`, `AiTextLoadingState`, `PageFlipState`, `BoardingPassFlapState`, `HoldButtonState`, `ActivityRingState`
  - `crates/notesys-design-system/src/kokonut_extra.rs` — `Spring2D`, `StatusIslandState`, `SaveStatusState`, `SlideToConfirmState`, `CardFlipState`, `CardStackState`, `DetentDialState`, `SpoilerState`, `ClipTrimmerState`, `ActivityTerrainData`, `ScrollIndexState`, `FlickCardSim` / `FlickTilt` (Kokonut UI Flick Card v2.0.0 by @dorianbaffier, MIT)
  - `crates/notesys-design-system/src/dissolve_delete.rs` — 800–1,400 grain curl-noise dust disintegration & reversible Undo
- **Zero-allocation `egui`/`wgpu` renderers**:
  - `src/ui/surfaces.rs` — unified `Pill`, `Popover`, `Sheet` surfaces with 1 px hairline borders
  - `src/ui/kokonut.rs` — `smooth_tab`, `dynamic_text`, `ai_text_loading`, `hold_button`, `apple_activity_ring`, `page_flip_book`, `bento_card`, `keycap_badge`, single-mesh `paint_dust_disintegration_mesh`
  - `src/ui/kokonut_suite.rs` — `status_island`, `save_status_pill`, `command_button`, `switch_button`, `slide_to_confirm`, `inline_alert`, `metric_card`, `activity_terrain`, `uptime_card`, `card_flip`, `spoiler_text`, `liquid_gauge`, `stacked_empty_state`, `detent_dial`, `clip_trimmer`, `scroll_index`, `flick_card` (Settings profile pass)
  - `src/ui/motion_components.rs` — `morph_dock`, `morph_action_banner`, `show_lecture_voice_bar` (`ai-voice`), `FlapTracker` (`boarding-pass`)

## Engineering Rules
1. Never add new `Color32::from_rgb*` literals in `src/ui/` — always use `design_palette()`, `token_color(...)`, `accent_color()`, `Color32::WHITE/BLACK/TRANSPARENT`, `.gamma_multiply(...)`, or `egui::Rgba::from_srgba_unmultiplied(...).into()`.
2. Keep every `Margin::same`, `Margin::symmetric`, and `CornerRadius::same` on the 4 px grid (`0, 1, 2, 4, 8, 12, 16, 20, 24`).
3. Route all animation repaints through `crate::perf::request_repaint_tier(...)` so settled UI consumes 0.0% idle CPU.
4. Keep `crates/notesys-design-system` zero-dependency with zero `.unwrap()`/`.expect()` in production code.
