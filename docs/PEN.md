# NoteSys pen pipeline

How pen input gets from a Wacom AES 2.0 digitizer (for example the Lenovo Precision Pen 2) to ink,
and how to check it on a real machine.

## Path

```
digitizer -> WM_POINTER* (window subclass, engine/pen_native.rs)
          -> PenPacket queue -> PenSession (engine/pen.rs): range, contact, buttons, telemetry
          -> touch events + tilt + hardware time -> InputTracker (engine/input.rs)
          -> stroke tools (ui/canvas/tools.rs) -> ink
```

* **Coalesced reports.** Each `WM_POINTERUPDATE` reads the pointer history, so every digitizer
  report between two messages becomes a sample, not one per frame.
* **Pressure.** The digitizer's HID "Tip Pressure" property is read with `GetRawPointerDeviceData`
  (4095 maximum on AES 2.0 = 4096 levels). If the device does not expose it, Windows' own value
  (0..1024) is used and the calibration page says so. It never claims 4096 levels it does not have.
* **Tilt** is `tiltX`/`tiltY` in degrees (up to about 60) and now changes stroke width for Pencil,
  Brush and Fountain pens. Tilt shading in Settings scales it.
* **Hover.** `POINTER_FLAG_INRANGE` without `INCONTACT` is hover: it shows the reticle and
  suppresses touch (Strict palm mode) without drawing.
* **Prediction.** A damped extrapolation (default 8 ms) is drawn as one extra sample at the live
  end of the stroke and is never stored.

## Side buttons

Windows reports the two side switches differently depending on the pen, so each logical button
reads a configurable source: Barrel switch, Eraser switch, Right-click or Middle-click. The
defaults (Button 1 = Barrel, Button 2 = Eraser switch) match most AES pens. If a button does
nothing, open **Settings > Stylus > Calibration**, press it, and look at which lamp lights; then use
**Detect** on that button to learn it.

Defaults: Button 1 hold = momentary point eraser. Button 2 hold = smart lasso, click = radial
palette. The eraser end = momentary stroke eraser.

## Checklist for the first run on real hardware

1. Calibration page: bring the pen near the screen. **In range** lights; the resolution line should
   read "4096 levels (Wacom AES 2.0 class)". If it says 1024, the HID properties were not exposed
   (note which pen and driver).
2. Press hard and release: "Highest level reached" should climb to 4095 or close to it.
3. Tilt the pen: the dial dot moves and Tilt X/Y change. Report rate should be well above 100 Hz.
4. Press each side button: the matching lamp lights. Note which lamps light for which button.
5. Draw on the test pad with a side button held: the eraser/lasso should not interfere with the
   pad, and the lamp stays lit.
6. In a notebook: hover (reticle appears, touch is ignored), hold Button 1 over ink (erases, and the
   previous pen returns on release), click Button 2 while hovering (radial palette opens at the
   nib), rest a palm beside the hovering pen (nothing happens), pinch with two fingers (works).
7. Mica: Settings > Appearance > Window Material. Needs Windows 11 22H2 or newer.

## Not verified without hardware

Everything above is unit-tested on synthetic packets, and the Windows layer compiles for
x86_64-pc-windows-gnu, but no test here can prove the real `WM_POINTER` values on a device.
