# Dependency & Security Audit (`v3.7.0-rc.1`)

- **Status:** **Partial (Static Source Checks Only; `cargo audit` / `cargo deny` Unexecuted Offline)**
- **Hardening Verified in Source:**
  - `src/engine/knowledge_js.rs`: 256 KB script limit, 32 MB QuickJS memory limit, 256 KB stack limit, 160 ms interrupt deadline, sandboxed `__vaultLoad` rejecting `.`-prefixed paths and path traversal, and UI **Safe Mode** toggle in `knowledge_vault.rs`.
  - `src/ui/skykeep_sqlite.rs`: `PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON`, fixed physical table allowlist, hex-encoded `CAST(X'...' AS TEXT)` literals (zero SQL injection), 32 MiB row-size cap, and attachment-overlap refusal on rich-note edits.
  - `src/ui/delphi_assets.rs`: 48 MiB image / 96 MiB PDF size caps, 8192×8192 decode limit, 80 MiB image allocation cap, atomic file writes.
- **Required Commands on Networked Dev Machine:**
```powershell
cargo audit
cargo deny check
cargo tree -d
```
