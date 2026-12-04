# Release Readiness Gate Decision (`v3.7.0-rc.14`)

## Verdict: **PRERELEASE (`3.7.0-rc.14`) — NOT CLEARED FOR STABLE RELEASE**

This archive resolves every confirmed static/runtime defect and completes every offline-implementable engine and UI integration (including `crates/notesys-text`, `src/prefs.rs` Default fix, MSRV `1.88`, DelphiTools memory caps, Skykeep integrity checks, and property-based tests).

It remains explicitly tagged **`3.7.0-rc.14`** until all release gates execute and pass on Windows (`pwsh tools/verify_release_gates.ps1 -RunReleaseTests -RunBench`):
- [ ] `cargo metadata --locked --format-version 1`
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo check --workspace --all-targets --locked`
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked` and `--release --locked`
- [ ] `cargo build --workspace --release --locked`
- [ ] `cargo audit` / `cargo deny check` / `cargo tree -d`
- [ ] Clean Windows installer build (`build_installer.ps1`) + v3.6 upgrade preservation test
- [ ] v3.6 vs. v3.7 release benchmark comparison (`PERFORMANCE_COMPARISON.md`)
- [ ] Native Windows screenshot matrix & real Wacom AES 2.0 stylus hardware verification
- [ ] Iced application shell & WGPU GPU renderer backend (if required for 3.7 stable)
