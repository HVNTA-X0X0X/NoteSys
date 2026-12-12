# Performance: method and results

## What was measured, and what was not

`src/bench.rs` runs the real app headlessly: the same toolbar, sidebar and canvas code the window runs, on a bare egui
context, with synthetic mouse and wheel events going through the same input path. A frame's cost is the CPU time to
**build the UI and tessellate it into the vertices the GPU would receive**. Not measured: GPU time, upload, display
scan-out, and the physical pen digitiser (a headless run has no pen). Input-event processing (the tool-input handler) is
timed separately from the end-to-end frame, and "pen-to-pixel" below means event in, vertices out.

The harness paces frames like a 120 Hz display (the wait is outside the timing) so background threads progress as
between real frames, and switches draw-and-hold off (it decides from wall-clock pauses, so on the slow baseline frames it
turned the scripted strokes into shapes).

## Platform and build

* Linux VM, Intel Xeon @ 2.1 GHz, 4 vCPU, 15 GB RAM, ext4 on a virtual disk, rustc 1.97.0 (2026-07-07), x86_64.
  Page-fault and allocation costs on a VM are higher than on a desktop, so absolute times are pessimistic;
  compare before and after, not against a frame budget on other hardware.
* `cargo test --release -p notesys` (profile `release`: opt-level 3, lto thin, codegen-units 1, strip symbols).
* Display: 1200 x 900 points at 1.5 pixels per point. Only the first-party code changed between the two runs; the
  baseline is the code as it was before this work plus the harness.

## Workloads

1. **Inking on a packed page:** one A4 page with 5,000 strokes (fountain, ballpoint, brush, highlighter, pencil mixed;
   about 3.9 million vertices drawn as vectors), then 24 strokes of 110 points written at two reports per frame.
2. **Pan and zoom through a heavy notebook:** 100 pages, 80,000 strokes, 50 embedded 1100 x 1500 images; a 420-frame
   fling, then 360 frames of Ctrl+wheel zoom between 40 % and 300 %.
3. **Editing while the autosave runs:** 60 pages, 24,000 strokes, 8 images, a 35.3 MB file; six strokes written, each
   followed by an autosave and 60 more frames of writing.

## Results (milliseconds per frame unless stated)

### 1. Inking on a 5,000-stroke page

| | before | after |
|---|---:|---:|
| idle frame p50 / p95 / p99 / max | 159.2 / 182.6 / 193.6 / 202.8 | 0.50 / 0.62 / 0.65 / 1.46 |
| frame while inking p50 / p95 / p99 / max | 97.8 / 124.3 / 156.4 / 181.5 | 0.58 / 0.86 / 1.10 / 2.81 |
| frames over 8.3 ms (120 Hz) | 1320 of 1320 | 0 of 1320 |
| pen-up frame p50 / max | 97.6 / 115.0 | 0.95 / 4.56 |
| vertices per frame | 3,914,949 | 36,382 (3,846 idle) |
| input-event processing p99 | 0.01 | 0.00 |
| live-stroke paint p99 | 0.10 | 0.07 |
| first frame on the page | 164 | 111 |

The page is drawn from cached tiles about 0.75 s after it is first shown (rendered on background threads; the frames
before that use the vector path and cost what they used to).

### 2. Pan and zoom, 100 pages

| | before | after |
|---|---:|---:|
| fling p50 / p95 / p99 / max | 27.7 / 35.5 / 42.8 / 214.4 | 0.43 / 0.86 / 5.95 / 13.9 |
| fling frames over 8.3 / 16.7 ms | 420 / 338 | 2 / 0 |
| zoom p50 / p95 / p99 / max | 26.1 / 46.0 / 75.1 / 92.5 | 3.6 / 52.2 / 58.9 / 106.2 |
| zoom frames over 8.3 / 16.7 ms | 219 / 218 | 162 / 99 |

The 214 ms fling spike before was an image decoded on the UI thread (UI-build max 192.5 ms). **The zoom result is only
partly fixed:** frames that are entirely on cached tiles cost 0.45 ms, but zooming out reveals about ten dense pages
that were never seen, and each needs a ~100 ms background render, so those frames still draw some pages as vectors
(304 of 360 frames contain one). Pages that have been seen are fast at any zoom within 0.25x to 4x of their copy.

### 3. Editing while the autosave runs

| | before | after |
|---|---:|---:|
| the autosave call on the UI thread, worst of 6 | 6786.5 | 1.3 |
| autosave calls longer than one 60 Hz frame | 6 of 6 | 0 of 6 |
| editing frames p50 / p99 / max | 3.59 / 12.29 / 20.53 | 0.42 / 1.04 / 5.95 |
| editing frames over 8.3 ms | 44 | 0 |
| time a save takes (now on the saver thread) | 6.7 s every time (blocking) | 6.7 s the first, about 1.0 s after |

## Not measured

GPU-side time and upload on real hardware; Windows (the code is cross-built for it and the Windows-only code paths are
unchanged, but this environment cannot run it); a physical pen; memory use over a long session; battery or CPU use of
the background render; power-loss behaviour of the disk (a failed write is tested with an injected error).
The commit-time line in the final run double-counted a nested timer (fixed afterwards, not re-measured in release).

## NoteSys v0.6.0 Optimizations
- Pure `wgpu` binary (legacy `glow` backend removed).
- O(1) incremental live vector stroke chunk streaming (`TAIL = 4`, 2-sample commit cadence) + Midpoint Quadratic Bézier mode.
- Off-thread recursive folder ZIP export with non-blocking UI polling.
- Zero steady-state allocations in `folder_3d_peek.rs` with zero idle GPU wakeups when springs settle.
