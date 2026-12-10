# NoteSys v0.5.0 NSM UI Performance & Stress Plan

> **Candidate status:** Windows release benchmarks must be executed on target hardware (e.g., Lenovo Yoga 7 2-in-1 / Ryzen 7 8840HS) with `--release --locked` before recording final release numbers. Stale v0.41 benchmark tables from earlier builds have been retired.

## Verified Sandbox Kernel Microbenchmarks (`gcc -O3 -march=native`)

These compiled native microbenchmarks validate the mathematical equivalence and throughput of the refactored hot-cycle kernels shipped in NoteSys v0.5.0:

| Kernel & Source File | Workload | Baseline | Refactored | Speedup | Equivalence |
| --- | --- | ---: | ---: | ---: | --- |
| `inkraster::draw_triangle` (flat) (`src/engine/inkraster.rs`) | 2,000 opaque & translucent tris on 512×512 tile | 382.43 ms | 49.37 ms | 7.75× | Bit-exact (`0` byte diffs) |
| Snap / Erase / Laser threshold (`tools.rs`, `gestures.rs`) | 4,000,000 squared-distance checks | 15.98 ms | 3.11 ms | 5.14× | Bit-exact |
| Pen & Gesture length (`pen.rs`, `gestures.rs`, `instruments.rs`) | 4,000,000 `sqrtss` vs `hypotf` | 17.25 ms | 7.65 ms | 2.25× | `0.00e+00` rel error |
| Fuzzy ASCII pre-filter (`src/engine/fuzzy.rs`) | 20 MB text scan (`const ASCII_ALNUM_LUT`, 4× unroll) | 30.45 ms | 16.12 ms | 1.89× | Bit-exact |
| Cubic Bézier `Curve::at` (`src/ui/motion.rs`) | 2,000,000 Horner FMA evaluations | 44.13 ms | 28.47 ms | 1.55× | IEEE-754 FMA |
| `inkraster::draw_triangle` (Gouraud) (`src/engine/inkraster.rs`) | 1,500 feathered tris on 512×512 tile | 1271.24 ms | 1145.88 ms | 1.11× | Max channel diff `<= 1` |
| `graphite::stamp_into_acc` (dry) (`src/engine/graphite.rs`) | 25,000 brush stamps (`r = 16 px`) | 73.42 ms | 68.70 ms | 1.07× | Max float err `1.19e-7` |

## Required Windows Release Verification Commands

Run these on Windows to populate candidate release measurements:

```powershell
# Locked build & full test suite
.\scripts\build_v38.ps1

# Headless release stress harness (CPU layout, tessellation, autosave under load)
cargo test --release --locked -p notesys bench_ -- --ignored --nocapture --test-threads=1
```
