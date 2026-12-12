# NoteSys motion & interaction guidelines

Adopted from the design-engineering guideline set (Emil Kowalski / Apple HIG-style rules), translated
to egui. The implementation lives in `src/ui/motion.rs`; this file is the rulebook.

## 1. Should it animate at all?

| How often the user sees it | Decision |
| --- | --- |
| Hundreds of times a day (tool switch, tab switch, keyboard shortcuts, undo/redo, ink itself) | No animation |
| Tens of times (hover, list navigation) | Tiny colour fades only (<= 120 ms) |
| Occasional (popovers, panels, toasts, menus) | Standard animation |
| Rare (onboarding, empty states) | May add delight |

Keyboard-initiated actions never animate. Every animation needs a purpose: feedback, spatial
consistency, state change, or preventing a jarring jump.

## 2. Curves and durations

* **Never ease-in.** Use `motion::EASE_OUT` (0.23, 1, 0.32, 1) for enter/exit and press feedback,
  `EASE_IN_OUT` (0.77, 0, 0.175, 1) for on-screen movement, `DRAWER` (0.32, 0.72, 0, 1) for sheets,
  `EASE` for hover colour.
* Press 80-160 ms, popovers 100-200 ms, toasts 400 ms in / 250 ms out. Nothing else over 300 ms.
* Exits are shorter than entrances and leave the way they came (toast slides back down).
* Nothing grows from nothing: popovers start at ~0 opacity and 10 px offset, never scale(0).

## 3. Interruptibility

`motion::tween` / `tween_move` retarget from the *presented* value (like a CSS transition) - toggling a
panel mid-flight or replacing a toast never jumps or restarts. No fire-and-forget keyframes.
`motion::Spring` carries velocity across retargeting (zoom spring-back).

## 4. Gestures

* Track phase is 1:1: ink, pan and pinch are driven straight from raw events (`engine/input.rs`),
  never through easing.
* Release phase hands velocity to physics: one-finger pan momentum decays from the lift-off velocity;
  a pinch released past 25% / 800% springs back (critically damped, no bounce).
* Rubber-band at limits: resistance grows with overshoot instead of a hard stop.
* A second finger cancels a one-finger gesture; a new touch interrupts momentum.

## 5. Feedback and targets

* Pressed state shows on pointer-DOWN and shrinks the control to ~0.94-0.97.
* Hover effects are gated off in touch/pen mode (no phantom hovers).
* Hit targets are at least 40 px in touch mode (invisible hit area, visual size unchanged).
* Tooltips wait 450 ms, then open instantly while another is open (egui grace time).

## 6. Reduced motion

Settings > "Reduce motion": slides / scale / spring overshoot are replaced by <= 120 ms fades
(`tween_move` snaps; `tween` caps at 120 ms; springs jump to target).

## 7. Performance

Animate only transform-like things (offsets) and opacity - cheap in egui. Idle frames repaint nothing
(`tween` only requests repaints while a value is in flight). Heavy geometry (stroke meshes) is cached,
never re-tessellated per frame.

## Where each rule lives

| Rule | Code |
| --- | --- |
| Curves, tween, spring, rubber band | `ui/motion.rs` |
| Icon button hover / press / active fade | `ui/icons.rs::icon_button` |
| Library card lift + press | `ui/library_view.rs::card_motion` |
| Toast enter/exit | `main.rs::show_toast_banner` |
| Text panel popover | `ui/text_editor.rs::ribbon` |
| Pinch rubber band + spring-back | `ui/canvas/viewport.rs::{zoom_about_ex, settle_zoom}` |
| Pan momentum, palm / pinch cancel | `engine/input.rs` |
| Reduced motion + touch mode flags | `main.rs` (`motion::set_reduced`, `set_touch`) |

## 8. Apple pass (spring physics, materials, type)

| Principle | Code |
| --- | --- |
| Panels slide on a critically damped spring (response 0.36 s), content travels with the edge, enter/exit share one path | `motion::animated_side_panel`, `spring_to` |
| Velocity handoff: pan release velocity = last ~100 ms; Apple deceleration (0.998 / ms -> flick travels v x 0.5 s) | `engine/input.rs` |
| Rubber band at scroll limits (hard asymptote 110 px), spring back on release | `canvas/viewport.rs::{apply_pan, settle_pan}` |
| Forgiveness over confirmation: undoable toast after scribble-erase / clear page | `NoteSysApp::notify_undoable`, `main.rs::show_toast_banner` |
| Translucent materials (solid under "Reduce motion & transparency") | `theme::glass` |
| Reduced motion follows the Windows "Show animations" setting | `motion::os_prefers_reduced_motion` |
| Dynamic-Type style interface size (scales text and layout together) | Settings > Interface size |
| Bouncy type: words spring in (underdamped, zeta 0.52, 45 ms stagger) | `widgets::bouncy_label`, `spring_curve` |
| iOS switch (bouncy knob) and segmented control (springing pill) | `widgets::{toggle, segmented}` |
| Icon pop on click (0.78 -> 1.0 with overshoot) | `icons::icon_button` |
| SF Pro Text / Display, size-specific tracking | `theme::{base_font_definitions, tracking_for, display}` |
