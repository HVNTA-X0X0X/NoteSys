# Build Verification Results (`v3.7.0-rc.1`)

- **Sandbox Environment:** Linux container without `rustc` or `cargo` (`which cargo` -> `NOT FOUND`).
- **Executed Locally in Sandbox:** Static delimiter/syntax verification and cross-file symbol/enum/signature inspection passed on all patched and newly added Rust files.
- **Required Commands on Windows Dev Machine:**
```powershell
cargo fmt --all -- --check
cargo metadata --locked --format-version 1
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
```
- **Lockfile Note:** `Cargo.lock` was updated strictly for the local workspace path packages (`notesys`, `notesys-setup`, `notesys-design-system`, `notesys-renderer`). No external crate checksums or registry entries were fabricated. Run `cargo metadata --locked --format-version 1` immediately to confirm Cargo accepts the lockfile cleanly.
