# NoteSys design tokens

The one page to read before touching the UI. Every value below is enforced somewhere in code (the file named
in brackets), so a change here is a change there.

## Colour
* **Accent**: chosen in Settings (default blue). One accent, used for selection, links, progress and the orbs.
  Everything accent-coloured derives from `theme::accent_color()`; no hard-coded blues. [`ui/theme.rs`]
* **Light / dark**: follows Windows unless set; `theme::is_dark()` decides, applied before the first frame
  (the splash included). Paper keeps its own colour. [`main.rs sync_theme`]
* **Status green** (done, synced) is always green, whatever the accent. [`ui/orb.rs`]

## Measured tokens
<!-- tokens:begin (generated: UPDATE_DESIGN=1 cargo test design_md) -->
| token | light | dark |
|---|---|---|
| text | `#172821` | `#edf7f0` |
| text, secondary | `#506358` | `#acc2b5` |
| text, muted | `#55675c` | `#9ab0a3` |
| icon | `#393c41` | `#e7e9ee` |
| card | `#fbfcf8` | `#202f28` |
| soft fill | `#eef2eb` | `#1c2b24` |
| control fill | `#e5eae3` | `#24332c` |
| border | `#d9dfd6` | `#34483e` |
| panel | `#fbfcf8` | `#17231d` |
| popover | `#fbfcf8` | `#263e34` |
| sidebar | `#f3f4ee` | `#17231d` |
| canvas backdrop | `#f3f4ee` | `#111b17` |
| tab bar | `#eef2eb` | `#14201a` |
| toolbar | `#fbfcf8` | `#1c2b24` |
| active tab | `#fbfcf8` | `#263e34` |
| segmented track | `#dfe2e7` | `#16171a` |
| segmented pill | `#ffffff` | `#424448` |

Default accent `#007aff` (with vibrancy 1.0). Grid unit 4 pt; control 32 pt; compact 24 pt.

<!-- tokens:end -->

## Layout
* **Grid**: every margin, gap and radius is a multiple of 4 pt; radii nest (outer = inner + padding). A test scans
  the sources and fails on an off-grid value. [`ui/grid.rs`]
* **Controls**: 32 pt icon buttons (24 compact). A floating bar's row is **38 pt** and every control in it shares
  that height and one centre line. [`ui/toolbar_view.rs PILL_ROW_H`]
* **Bars never exceed the window**: a bar with many choices opens them from one button (shapes). [`ui/preview.rs`]

## Motion
* One easing family, springs for pops; reduced-motion switches them off. [`ui/motion.rs`]
* **Saving** is shown on the notebook's tab: a thinking orb (accent-coloured) while it is saved and synced, then a
  green circle with a check that rests for ~2 s. No banner for success; only failures get one. [`ui/orb.rs`]
* **Background work** (OCR recognition, speech synthesis, cloud sync) uses the same thinking orb. [`ui/orb.rs`]
* **Splash**: the card, its glow, edge, shadow and progress bar take the accent; the card and the title follow
  light / dark; it ends in the home screen's own colours. [`ui/splash.rs`]

## Checks
* Layout lint on every tool bar in light and dark (clipped, overlapping, off the centre line). [`demo/lint.rs`]
* Recording mode films real screens and runs the same checks per frame. [`docs/DEMO.md`]

## UX laws, and where they are applied
* **Jakob's law**: the app behaves like the tools people already know: Ctrl+W closes a tab, Ctrl+Tab / Ctrl+Shift+Tab
  switch tabs, middle-click closes a tab, Ctrl+S / Z / F as everywhere, Esc closes popups, tabs and a tool bar like
  GoodNotes. [`main.rs`, `ui/toolbar_view.rs`]
* **Hick's law**: fewer choices at once. The Smart Tools drawer's cards (math, handwriting, study tools, tasks) are folded until opened. Shapes open from one button instead of eighteen. Advanced cloud keys are folded.
* **60-30-10**: about 60% neutral (page, panels), 30% chrome (tab bar, toolbar), 10% accent. The recorder measures a
  poster's split and fails past 20% accent. [`demo/lint.rs`]
* **Von Restorff**: the one primary action of a card is the one filled thing in it (Install, New, the active tool); everything else is quiet.
* **Aesthetic-usability**: one grid, one row height, one icon family (enforced by tests), one set of motion curves.
* **Peak-end**: the ends of tasks are crafted: the tab's orb becomes a green check; good-news toasts carry the same check;
  the splash lands in the home screen's own colours.
* **Zeigarnik**: unfinished work stays visible: the tab orb while saving, "N more pages" while reading handwriting, a
  warning dot on the library's cloud icon while a service chosen in Setup still waits for its sign-in, the .

## Appearance options
Everything in this file that is a choice (bar colours, dark flavour, density, corners, icon style and weight, motion,
splash) is an option under Settings > Appearance; see docs/APPEARANCE.md. The defaults are the values in the token table.
