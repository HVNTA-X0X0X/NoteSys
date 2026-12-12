# NoteSys Privacy Policy

NoteSys is a **local-first, offline-capable native Windows desktop application** licensed under the MIT License. There is no NoteSys account, no NoteSys cloud server, no advertising SDK, and **zero telemetry, analytics, or crash-reporting phone-home**.

## 1. Local Storage & Credential Encryption

All notebooks, folders, preferences, and caches are stored on your own device:

- **User notebooks & profile:** `Documents\NoteSys\` (`notebooks\*.notesysnote` / `*.notes`, `library_index.json`, `profile\account.json`).
- **Caches & logs:** `%LOCALAPPDATA%\NoteSys\` (`thumbs\`, `cache\`, `cloud\`).
- **Cloud credentials & tokens:** Stored exclusively in `%LOCALAPPDATA%\NoteSys\cloud\vault.bin` (or your configured cloud directory) encrypted at rest using **Windows Data Protection API (`CryptProtectData` / DPAPI)** scoped to your Windows user account on your machine. OAuth tokens, client secrets, WebDAV passwords, and CloudKit API tokens are never written to plain-text JSON/TOML configuration files.
- **Password-locked notebooks:** Encrypted with **ChaCha20-Poly1305** using keys derived via **Argon2id** (64 MiB, 3 passes). Locked notebooks do not store plaintext thumbnails or search snippets in `library_index.json`.

## 2. Outbound Network Connections (Opt-In Only)

NoteSys makes **zero** background network requests on startup or during offline use. Outbound network connections occur **only** when you explicitly configure or invoke one of the following features:

1. **Google Drive Sync** (user-initiated):
   - Endpoints: `https://accounts.google.com/o/oauth2/v2/auth`, `https://oauth2.googleapis.com/token`, `https://oauth2.googleapis.com/revoke`, `https://www.googleapis.com/drive/v3/...`.
   - OAuth Scope: `https://www.googleapis.com/auth/drive.file` (restricted to files created or opened by NoteSys in your `NoteSys` Drive folder).
2. **OneDrive Sync** (user-initiated):
   - Endpoints: `https://login.microsoftonline.com/common/oauth2/v2.0/...`, `https://graph.microsoft.com/v1.0/...`.
   - OAuth Scopes: `Files.ReadWrite` and `offline_access` (used to sync your `NoteSys` folder in OneDrive).
3. **iCloud Sync via CloudKit JS** (user-initiated):
   - Endpoints: `https://cdn.apple-cloudkit.com/ck/2/cloudkit.js` (loaded in your system browser via a localhost-only `127.0.0.1` loopback bridge protected by a per-session secret path token, `Host`/`Origin` validation, and strict `Content-Security-Policy`).
4. **WebDAV Sync** (user-initiated):
   - Endpoint: The exact WebDAV server URL you configure in Settings > Cloud.
5. **Desktop Sync Folder Mirroring** (optional):
   - Writes locally to your installed Dropbox, Google Drive, OneDrive, Proton Drive, or iCloud Drive sync folder; NoteSys does not make direct network calls for these providers.
6. **On-Demand OCR Model Download** (user-initiated from Settings > Text Recognition):
   - Endpoint: `https://huggingface.co/...` to download ONNX OCR models into your local app data folder. Once downloaded, OCR runs 100% locally on your CPU/DirectML GPU.
7. **Online Translation** (user-initiated when translating selected text):
   - Endpoints: `https://api.mymemory.translated.net/get` or `https://translate.googleapis.com/translate_a/single`.
8. **Optional Local Zotero Connector** (user-initiated citation import):
   - Endpoint: `http://127.0.0.1:23119` (loopback only, local Zotero desktop app).

## 3. Data Deletion, Sign-Out & Cache Wipe

You have full control over your local and cloud data:

- **Delete a note or folder:** Moves it to the Recycling Bin (auto-purged after 30 days, or permanently deleted on demand). Permanent deletion removes the local archive, recovery snapshots, and local sync index entries, and moves the remote cloud copy to your cloud provider's trash if connected.
- **Sign out & revoke tokens:** In **Settings > Cloud & Sync**, click **Disconnect** on any provider or **Sign Out All & Clear Tokens** to revoke/clear OAuth tokens and wipe the DPAPI credential vault.
- **Clear local caches:** Click **Clear Local Caches & Temp Files** in **Settings > Cloud & Sync** to remove cached thumbnails, preview caches, and temporary files.
- **Complete removal:** Uninstall NoteSys via Windows **Apps & features** (or `Uninstall.exe`) and delete `Documents\NoteSys\` and `%LOCALAPPDATA%\NoteSys\`.
