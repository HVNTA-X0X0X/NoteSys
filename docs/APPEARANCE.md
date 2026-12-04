# Appearance, splash screen and motion

Settings > Appearance > **Look & feel** and **Splash screen**. Everything lives in `src/appearance.rs` (one struct, saved
to `appearance.json` beside the cloud settings) so a whole look can be saved by name, exported to a file and imported.

## Look & feel
| Group | Options |
|---|---|
| Colour | toolbar (Navy / Accent / White / Black), tab bar (Navy / Accent / Black), dark mode (AMOLED / Soft grey / Midnight), colour behind the page, dark at night (hours) |
| Layout | density (Compact / Comfortable / Spacious), left-handed (page panel on the other side) |
| Size and icons | interface size 85-150 %, corners (Sharp / Soft / Round), icon style (Sharp / Rounded), icon weight (Light / Regular / Bold) |
| Motion | Full / Reduced / Off, speed 0.5-1.5x, save indicator on tabs, how long the green check stays |
| Saved looks | save under a name (Study, Meeting, ...), use, delete, import / export a file, reset |

Not built yet (ideas from the list): toolbar on the bottom or a side rail, floating-bar pinning and size, pen-bar contents,
default tool / barrel-button actions, cursor styles, sounds, per-notebook looks, sidebar width and auto-hide.

## Splash screen
Style (grow / fade / none), speed (snappy / default / slow), presets (AMOLED, Paper, Midnight, Minimal), background colour
and an optional gradient, accent for glow / edge / bar, text colour, title and tagline, version / progress / glow on or off,
icon lands in the title bar or stays centred, card corner radius, and **Play the splash** to preview.
A custom picture as the icon is not built yet. A long title or tagline is cut to fit.
Recordings can load a look from a file: `NOTESYS_LOOK=my-look.json`.

## Rounded icons
`tools/soften_icons.py` writes `assets/icons_soft` from `assets/icons`: every corner of polygon-style geometry becomes a small
curve (radius 2.2 on the 24 grid); curved and arc geometry is left exactly as drawn. Tests keep both sets in step.

## Motion (the iOS animation guide, in Rust)
The guide's ideas, applied:
* **Springs, not curves.** `ui/motion.rs` solves a spring exactly (SwiftUI's duration + bounce), so it is a few float
  operations per value per frame, behaves the same at 30 or 240 fps, and never needs sub-stepping.
* **Interruption = retarget.** A spring keeps its velocity when its target changes, so reversing a panel mid-flight is smooth.
  Every `tween` / `spring_to` in the app now goes through it.
* **A small vocabulary.** `QUICK` 0.20 s (press, toggle), `STANDARD` 0.35 s (state changes), `NAVIGATION` 0.45 s (panels,
  sheets), `PLAYFUL` 0.5 s with bounce (the save check); plus system-style `SMOOTH`, `SNAPPY`, `BOUNCY`, `INTERACTIVE`.
* **Reduce Motion is not optional.** Reduced: no bounce, nothing longer than 0.15 s, fades only. Off: everything snaps.
  The Windows animation setting counts as Reduced.
* **Brevity.** Micro-interactions stay under about 0.25 s; the only long moment is the splash.
Tests: no overshoot for critically damped springs, overshoot grows with bounce and stays tasteful, frame-rate independence,
velocity-preserving retarget, stability for huge steps, and the ordering of the presets.
