# Phase 2E: sign-in, cloud sync, trash

| requirement | where | verified by |
|---|---|---|
| WinHTTP TLS client | `cloud/http.rs` (Windows: WinHTTP, TLS 1.2/1.3, system certificates and proxy; elsewhere plain http only, https refused) | compiles for `x86_64-pc-windows-gnu`; **not run on Windows**. The plain client is tested against a loopback server (`http::tests`) |
| DPAPI / encrypted credential vault | `cloud/vault.rs` (Windows: `CryptProtectData`; elsewhere ChaCha20-Poly1305 with a key file) | `vault::tests`: no plain text on disk, tamper detection, a copied vault alone cannot be opened. DPAPI compiles for Windows, **not run there** |
| PKCE OAuth | `cloud/oauth.rs` (S256, loopback redirect, state check, refresh) | RFC 7636 test vector, forged-state rejection, full code exchange and refresh against a loopback server |
| Email / password auth | `cloud/provider.rs` `WebDav` (Basic over TLS; password in the vault only) | `provider::tests`, `manager::tests` (password never in a settings file) |
| Cloud providers | Google Drive, OneDrive (Graph, large-file upload sessions), WebDAV, iCloud Drive folder | request/response shape tested against loopback stand-ins; **never run against the real services** (no accounts or client IDs here) |
| 3-way conflict resolution | `cloud/merge.rs`, `cloud/sync.rs` | `merge::tests`, `sync::tests`: page-level merge, both-edited pages kept as copies, edit-beats-delete, backups before replacing |
| Share links | `CloudProvider::share_link` per service | provider tests; iCloud has no API, so it says so |
| Recents, pins, watched folders, tags | `cloud/localindex.rs`, `ui/cloud_page.rs` | `localindex::tests` |
| 30-day trash recovery | `cloud/trash.rs`, `LibraryIndex.trashed_at`, Recycling Bin cards ("N days left") | `trash::tests`; cloud copies go to the service's own trash on permanent delete |
| UI | Settings > Cloud & Sync, notebook menu (Sync Now, Copy Share Link, Pin) | screenshots of the real app |
| **Gate** | `cloud/gate.rs` | one end-to-end run: PKCE sign-in, upload, two-sided edit merged without loss, share link, trash, no secret in plain text, sign-out |

You supply the OAuth client IDs (Google Cloud "Desktop app", Microsoft Entra public client): no shared
keys are shipped.
