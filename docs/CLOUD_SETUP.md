# Setup checklist

NoteSys ships no cloud keys: each service needs an app registration that only you can make.

## Google Drive
1. console.cloud.google.com: create a project, enable the **Google Drive API**.
2. OAuth consent screen: add yourself as a test user (scope `drive.file`).
3. Credentials > Create credentials > OAuth client ID > **Desktop app**. Copy the client ID (and the
   secret, which Google issues for desktop clients).
4. NoteSys > Settings > Cloud & Sync > Google Drive: paste them, then **Connect Google Drive**.

## OneDrive
1. entra.microsoft.com > App registrations > New registration, "Accounts in any organizational
   directory and personal Microsoft accounts".
2. Authentication > add a **Mobile and desktop** platform, redirect URI `http://localhost`; allow public client flows.
3. API permissions > Microsoft Graph > delegated **Files.ReadWrite** and **offline_access**.
4. Paste the Application (client) ID into NoteSys, then **Connect OneDrive**.

## iCloud (CloudKit JS)
1. developer.apple.com (paid account) > Certificates, Identifiers & Profiles > Identifiers > iCloud Containers:
   create `iCloud.com.<you>.notesys`.
2. icloud.developer.apple.com/dashboard > the container:
   * Schema > Record Types > new **NoteSysNote** with fields `name` (String), `size` (Int64),
     `modified` (Timestamp), `data` (Asset);
   * Indexes: **Queryable** on `recordName` (and `name`); Metadata index on `modified`;
   * API Access > API Tokens > new token. Sign-in callback: **postMessage**; allowed origin
     `http://127.0.0.1:17420` (the port shown in NoteSys; the default can be changed in the config file);
   * deploy the schema to Production when you move off the Development environment.
3. NoteSys > Settings > Cloud & Sync > iCloud (CloudKit): container, API token, environment; then
   **Connect iCloud**. A browser tab opens, sign in with your Apple ID and leave the tab open.

## Where things are checked
`docs/PHASE2E.md` for what each test proves; CloudKit's page script is tested against a fake CloudKit with
Node, never against Apple's servers.


## Desktop apps (no sign-in inside NoteSys)

Dropbox, Proton Drive, Google Drive for desktop and OneDrive keep a normal folder in step with the cloud. NoteSys writes each saved notebook into `<that folder>\NoteSys` using the same merge engine as the other providers (conflicts become a "(Conflict Copy)" file), and the service's own app uploads it. Setup can install the apps with winget; see `src/cloud/services.rs` for the package ids and the places each app's folder is looked for (OneDrive: `%OneDrive%`, Dropbox: `info.json`, Google Drive: `~\My Drive` or `X:\My Drive`, Proton Drive: `~\Proton Drive`, iCloud: `~\iCloudDrive`). Not verified on a real Windows PC: the winget package ids for Proton Drive and the exact folder names Proton Drive and Google Drive use.
