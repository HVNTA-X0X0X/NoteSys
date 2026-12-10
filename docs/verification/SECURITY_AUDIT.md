# Dependency & Security Audit (`v0.5.3`)

- **Status:** Static source checks applied; `cargo audit` / `cargo deny` must be executed on a networked Windows build machine.
- **Hardening Verified in Source:**
  - `src/model/lock.rs` & `src/model/masterlock.rs`: Argon2id (64 MiB, 3 passes) + ChaCha20-Poly1305 authenticated encryption with KDF parameters and salt bound as AAD; keys stay in memory only; locked notes omit plaintext search snippets and thumbnails.
  - `src/engine/knowledge_js.rs`: 256 KB script cap, 32 MB QuickJS memory cap, 256 KB stack limit, 160 ms interrupt deadline, traversal-safe `__vaultLoad`, and **Safe Mode** toggle in `knowledge_vault.rs`.
  - `src/engine/asyncload.rs`, `src/model/archive.rs`, `src/ui/text_editor.rs`: 256 MiB per-entry / 512 MiB cumulative archive limits, 128 MiB image decode allocation cap, 4096 px image/PDF bounds, and 24 MiB rich-text undo cap.
  - `src/model/import_safety.rs`, `src/engine/formats.rs`, `src/engine/xopp.rs`, `src/model/backup.rs`: shared Zip Slip path sanitization (including Windows reserved device names), bounded `Read::take` anti-decompression-bomb limits, and magic-byte + size validation on imports.
  - `src/cloud/vault.rs`, `src/cloud/oauth.rs`, `src/cloud/cloudkit.rs`, `src/cloud/manager.rs`: DPAPI-encrypted token & client-secret storage, `zeroize` on drop, redacted `Debug`, strict loopback CSP/Origin/header hardening, and Google RFC 7009 token revocation on sign-out.
- **Required Commands on Networked Dev Machine:**

```powershell
cargo audit
cargo tree -d
```
