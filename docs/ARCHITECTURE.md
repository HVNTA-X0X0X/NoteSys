# Storage, GoodNotes migration and cloud auto-save

```
 drop / dialog / folder
        |                       +-------------------------------+
        v                       |  src/migrate                  |
  scan() --> convert() --> write_note() --> Report              |
  (folders,   (pages, text,    (encode, verify, atomic write,   |
   kinds)      assets)          never overwrite, keep original) |
                                +---------------+---------------+
                                                v
                                   <id>.notesysnote   (src/model/nsn.rs + archive.rs)
                                        ^                |
   editing --(400 ms quiet)--> atomic save               | saved? -> AutoSync (2 s quiet)
                                                         v
                                              CloudProvider (src/cloud)
                         +----------+-------------+--------------+------------+
                         | Google   | OneDrive    | iCloud       | WebDAV /   |
                         | Drive    | (Graph)     | (CloudKit JS | iCloud     |
                         | PKCE     | PKCE        |  via page)   | Drive dir  |
                         +----------+-------------+--------------+------------+
                  sync_notebook(): upload / download / 3-way merge / "(Conflict Copy)"
```

## `.notesysnote` (src/model/nsn.rs)

| bytes | meaning |
|---|---|
| 0-7 | `NSYSNOTE` |
| 8-9 | version, little endian, `0x0100`; a different major version is refused with "update NoteSys" |
| 10-11 | flags (bit 0: entries may be deflated) |
| then | entries: tag, flags, name, raw length, stored length, CRC-32, bytes; each deflated on its own unless that is bigger |
| last 32 | SHA-256 of everything before it |

Entries are the logical parts of a note: `manifest.json` (id, title, created / modified, folder,
tags, cover and canvas / paper settings, page order, outline, audio list), `pages/<id>.json` (strokes with
points, pressure, tilt, colour, width and timestamps; text boxes; shapes; images; sticky notes;
recognised text), `thumbnails/<id>.png`, `assets/*` (pictures, PDFs, audio), `brushes/*`.

* `encode_notesysnote(&Notebook, &NotebookAssets) -> Vec<u8>` and `decode_notesysnote(&[u8])`
  (src/model/archive.rs). A foreign, truncated, bit-flipped or newer file fails with a clear error.
* Saving: temp file in the same folder, flushed, renamed over the target (`write_atomically`); unchanged
  pages and assets are copied from the previous file without recompressing, so saving a big notebook
  costs what changed. Password-protected notes seal the same bytes.
* Autosave waits for 400 ms without edits, and never longer than 3 s from the first unsaved change.
* Notes made by older versions (`.notes` ZIP) are converted once at start; the old file moves to
  `notebooks/legacy/`. Password-protected old notes stay `.notes` until unlocked. `.notes` ZIPs are
  still read and can still be imported.

## GoodNotes migration (src/migrate)

1. **scan**: files and folders (and ZIPs of exports, unpacked safely) are classified: `.goodnotes`,
   PDF, `.notesysnote`; each item remembers its folder path, which becomes NoteSys folders.
2. **convert**: a `.goodnotes` package gives its imported PDFs as pages, pictures as pages when there is
   no PDF, readable text as searchable text, and every raw page file is kept inside the note.
3. **write**: encoded, read back and verified, written atomically with a new id, title made unique
   (`Title (Migrated 1)`), original archived to `imports/originals/`.
4. **report**: converted notes, folders kept, assets carried, every warning.

**Not done: GoodNotes handwriting strokes are not decoded.** Their format is proprietary and no real
`.goodnotes` file was available to check a decoder against, so the notes keep their PDF / picture pages
and text but not the ink, and say so in the report. Send a real file and this is the next step.

## Cloud (src/cloud)

One `CloudProvider` trait (`list / download / upload / trash / share_link`); the sync engine, merge,
conflict copies and the auto-save queue work on that trait only.

* Google Drive, OneDrive: OAuth 2.0 + PKCE with a loopback redirect, tokens in the encrypted vault,
  files in a `NoteSys` folder. A note that keeps conflicting is saved beside the other copy as
  `Title (Conflict Copy).notesysnote`; edits on both sides are otherwise merged page by page.
* iCloud: CloudKit JS exists only in browsers. NoteSys serves a small page on `127.0.0.1` (secret path,
  Host header checked) that loads `cloudkit.js`, signs in with `setUpAuth()` / `whenUserSignsIn()` and
  executes list / upload / download / delete commands against `privateCloudDatabase`, the note as a
  `CKAsset` in record type `NoteSysNote`. **iCloud therefore syncs while that browser tab is open.**
  Without CloudKit settings, "iCloud" uses the iCloud Drive folder instead.
* Status line: `Saved locally`, `Syncing...`, `Synced to X ✓`, `Offline` (retries every 30 s).

## NoteSys v0.6.0 Updates
- Pure `wgpu` renderer (`glow` removed across workspace).
- Extracted `src/ui/library_finder.rs` (Apple Finder Miller Columns + off-thread ZIP export) and `src/ui/knowledge_embed.rs` (Notion inline properties + Obsidian transclusions).
- Renamed `step2b/c/d.rs` to `selection_tools.rs`, `measurement_tools.rs`, and `document_tools.rs`.
- Added native GoodNotes 6 `bv41` LZ4 + TPL markup decoder (`src/migrate/goodnotes.rs`) and leveled logger (`src/logging.rs`).
