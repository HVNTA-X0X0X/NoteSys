# NoteSys v0.5.0 NSM UI parity update verification

## Linux workspace

- `cargo check --workspace --all-targets --locked` passed with Rust 1.92.0.
- `cargo test --workspace --locked` passed with 1,237 passed, 0 failed, and 17 ignored.
- Tests cover caption parsing, inline caption timing, quoted spreadsheet clipboard round trips, invalid paste protection, pinned column layout, PDF export dimensions, and notebook loading safety.
- These runs use the existing locked dependencies and use ONNX Runtime 1.23.2 and the system ALSA library through isolated Linux build paths. The source package preserves `Cargo.lock` and the release profile.
- Headless tests include the ink-cache geometry check. A fresh native frame-time comparison remains open.

## Release status

Windows GUI, DPI, Narrator/NVDA, pen, and GPU checks remain pending. The catalog gate fails while any in-scope reference lacks individual source coverage and passed Windows verification. See [the parity matrix](../UI_PARITY_MATRIX.md) and [catalog snapshot](../UI_PARITY_CATALOG.csv).
