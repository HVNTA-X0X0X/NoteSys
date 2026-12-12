# Release Readiness Gate Checklist (`v0.6.0`)

## Status: **CANDIDATE — PENDING WINDOWS RELEASE GATES**

Run the locked Windows verification pipeline (`.\scripts\build_v38.ps1`) and confirm all gates pass before shipping:

- [ ] `python tools/audit_v38_stack.py`
- [ ] `cargo check --workspace --all-targets --locked`
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked`
- [ ] `cargo test --workspace --release --locked`
- [ ] `cargo build --workspace --release --locked`
- [ ] `cargo audit` / `cargo tree -d`
- [ ] Clean Windows installer build (`scripts/build_v38.ps1`) + upgrade preservation test
- [ ] Same-machine Windows release benchmark comparison (`src/bench.rs`)
- [ ] Native Windows visual & DPI sweep (100%, 125%, 150%, 200%) + Wacom AES 2.0 stylus hardware check
