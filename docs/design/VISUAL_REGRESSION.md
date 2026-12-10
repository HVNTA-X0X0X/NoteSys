# Visual Regression Testing Plan & Current Status

## Current Status: BLOCKED / UNTESTED IN SANDBOX
This build environment lacks `rustc`/`cargo`, a Windows GPU/DWM display server, and stylus hardware. **No screenshots have been captured or visually inspected in this turn.**

## Existing Static & Headless Checks
- `src/ui/design_check.rs`: validates 24×24 SVG icon grid, stroke weights (`1.6`/`1.7`/`1.2`), round caps/joins, `icons` vs `icons_soft` parity, Notebook AI removal, and anti-slop guardrails.
- `src/ui/delphi_tools.rs::launcher_tests`: headless `egui::Context` layout verification at narrow (`340px`) and wide (`900px`) viewports.

## Required Windows Native Capture Matrix (Run Locally)
Capture native screenshots (never browser mockups) across:
- **Resolutions:** `1280×720`, `1366×768`, `1920×1080`, `2560×1440`, `3840×2160`
- **DPI Scales:** `100%`, `125%`, `150%`, `200%`
- **Themes:** Light, Dark Soft Grey, Dark AMOLED, Dark Midnight, High Contrast
- **Edge Cases:** narrow/split windows, long filenames (`middle_truncate`), empty & 1,000-page notebooks, edge-of-window popovers, and Windows Precision Pen 2 (Wacom AES 2.0) live ink latency.
