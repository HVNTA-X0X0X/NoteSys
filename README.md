# NoteSys

A native Rust Windows **Vector Digital Notebook & PDF Annotation Suite**.

## Build & Run

Requires the Rust toolchain (`rustc` + `cargo`) with MSVC on Windows.

```powershell
# Run tests
cargo test

# Run in debug mode
cargo run

# Build optimized standalone Windows GUI executable (target/release/notesys.exe)
cargo build --release
```

## Installer (`NoteSys-Setup.exe`)

`crates/notesys-setup` is a small egui installer that looks like the app. The finished `NoteSys-Setup.exe` is the installer plus a compressed copy of `NoteSys.exe` appended to its end by `crates/notesys-pack`:

```powershell
cargo build --release -p notesys -p notesys-setup -p notesys-pack
mkdir dist
target\release\notesys-pack.exe target\release\NoteSys-Setup.exe target\release\notesys.exe dist\NoteSys-Setup.exe
```

It asks for administrator rights, then:

* installs the program to `C:\Program Files\NoteSys` (any folder can be chosen) together with `Uninstall.exe` (a copy of Setup without the program inside, so it stays small);
* creates `%LOCALAPPDATA%\NoteSys` (logs, cache, install record) and `Documents\NoteSys` (`notebooks`, `profile`), where all of your own data lives;
* adds Start-menu and desktop shortcuts, makes `.notes` notebooks open with NoteSys, and adds the "Apps & features" entry. It opens NoteSys as the normal user when it finishes.

Double-clicking a `.notes` file opens it in the running NoteSys (only one copy runs at a time; a second launch hands its files over and exits). A notebook that is already in your library is opened, not duplicated.

Uninstalling removes only what Setup created. Your notebooks in `Documents\NoteSys` stay unless you tick "Also delete my notebooks" (it only deletes a folder named `NoteSys`).
Cloud services: after the folder page Setup asks which cloud services you use (iCloud Drive, Google Drive, OneDrive, Dropbox, Proton Drive). Apps this PC does not have are installed with `winget` (`winget install --id <id> -e --silent --accept-package-agreements --accept-source-agreements`; iCloud comes from the Microsoft Store source), and each service's sync folder gets a `NoteSys` folder. NoteSys always saves to `Documents\NoteSys` first, then copies every saved notebook into the `NoteSys` folder of each chosen service; that service's own app does the uploading. The choice is stored in `%LOCALAPPDATA%\NoteSys\install_choices.json`; if an app still needs its first sign-in, NoteSys switches it on by itself (checked every 20 s) once the app's folder appears. Settings > Cloud & Sync > Desktop apps shows and changes this later. Uninstalling never removes those apps or the cloud copies.
Command line: `NoteSys-Setup.exe --silent [--dir <folder>] [--no-shell] [--no-associate] [--cloud dropbox,onedrive]` (ids: icloud, google, onedrive, dropbox, proton), `Uninstall.exe --uninstall --silent`.

## First run

NoteSys shows a splash (with the size of this build), then asks you to create a local account: name, `@username`, optional picture. The username and the join date are sealed with a keyed checksum in `Documents\NoteSys\profile\account.json`, so editing the file is detected (Settings > Account shows "Verified"). Then an interactive tour has you try the real tools in a "Welcome to NoteSys" notebook; replay it from Settings > Account.

## Math Assist (inline)

Write an expression and an `=` with the pen, rest for a moment, and the answer appears after the `=` in blue handwriting (`12+30=` gives `42`, `5` with a raised `2` gives `25`, `2x+5=17=` gives `x = 6`; an `x` between two numbers is a times sign). A "?" chip beside the answer opens **Teach me**: the working, one operation at a time, in the right order. Editing or erasing the expression removes its answer; Undo takes the answer back off the page. Switch it off under Settings > Document Editing.

Recognition is built in (`engine/mathink.rs`, a point-cloud matcher over the shapes in `engine/strokefont.rs`), so it runs offline on every system. It reads digits, `x`, `+ - / ( ) . =`, `÷`, and raised digits as exponents. It is not a general handwriting recogniser: fractions written with a bar, roots and function names are not read from ink. The typed solver in the Math drawer still handles those.

## Flowchart connectors

Shapes > Connector (the elbow arrow at the end of the strip). Drag from one shape to another: the ends glue to the nearest side of the shapes they start and end on, the route goes around other shapes with right-angled bends, and it follows when you move or resize either shape. Choose Elbow, Straight or Curved, and Plain, Arrow or Both heads; the same controls restyle a selected connector. Drag an end handle to detach it or glue it to another shape (`model/connectors.rs`).

## Text boxes

While editing: bullets, numbers and dashes (the list button; Enter continues the list, Enter on an empty item ends it), fill colours, Ctrl+B/I/U, font, size and spacing. Rotated boxes are edited upright and turn back when you finish.

## Performance

How the app stays fast on dense pages and big notebooks (all of it off the UI thread, none of it visible):

* **Autosave never blocks.** A save is a snapshot (a clone of the page list; stroke samples and asset files are shared, not copied) handed to a saver thread (`model/saver.rs`). The worker serializes, renders thumbnails, compresses and writes; the file is replaced by an atomic rename of a synced temp file, so a crash or a full disk leaves the previous file intact. Entries that did not change since the last save (pages, their thumbnails, images, the source PDF) are copied across still compressed (`model/archive.rs: save_notes_archive_incremental`), so the cost of a save follows what you changed, not the size of the notebook. Edits made while a save runs are not in it and are saved next; a failed save keeps the document dirty, tells you and retries; closing a tab or quitting waits for a save in flight. The library index is written by its own coalescing thread. The `.notes` format is unchanged.
* **Fast ink on dense pages.** A page with hundreds of strokes costs millions of vertices to draw every frame. Once its ink stops changing it is rendered in the background into 512 px tiles (`engine/inkraster.rs` is a small software rasteriser that follows the GPU's rules; `engine/inkcache.rs` builds them from the very same triangles egui would draw) and drawn as a few textured rectangles (`ui/canvas/ink_layer.rs`). The vector path stays the source of truth: a cached copy is drawn only while it provably matches the page (per-stroke fingerprints); strokes written since are drawn over it as vectors; an erase, undo, recolour, move, selection, new highlighter, audio playback or a whiteboard uses the vector path until a new copy is ready. Pencil and imported-brush strokes are included. Settings > Troubleshooting > Performance turns it off; `NOTESYS_NO_INK_CACHE=1` does the same, `NOTESYS_INK_CACHE_MIN=<n>` changes the 200-stroke threshold.
* **Images and PDF pages load in the background** (`engine/asyncload.rs`), newest request first, with pages about to scroll into view prepared ahead and a lower-resolution stand-in while a sharper render is pending.
* Smaller things: a committed stroke is added to the spatial index instead of rebuilding it, the lasso membership test is a set lookup, and off-screen shapes are skipped.

Measure it yourself (release profile, as shipped; the numbers are CPU time to build and tessellate a frame, the GPU is not measured):

```text
cargo test --release -p notesys bench_ -- --ignored --nocapture --test-threads=1
BENCH_SCALE=0.2 ...   # smaller notebooks for a quick run
```

Three workloads (`src/bench.rs`): inking on a 5,000-stroke page, a fling and zoom through 100 pages (80,000 strokes, 50 images), and editing while the autosave of a 24,000-stroke notebook runs.

## Architecture

UI/motion rules: see `docs/MOTION.md`. The canvas is split into `src/ui/canvas/` (viewport, tools, paper, zoom window, editors, overlays).


- `src/main.rs` — Windows GUI entry point (`eframe`), global shortcuts, drag-and-drop import, auto-save, integration tests
- `src/model/` — `ink.rs` (immutable vector strokes, shapes, text boxes, sticky notes, images, occlusion tape), `document.rs` (notebooks, whiteboards, text docs, paper templates, PDF links & outline), `library.rs` (folders, workspaces, elements, SM-2 flashcards), `archive.rs` (`.notes` ZIP persistence)
- `src/engine/` — `smoothing.rs` (EMA + Catmull-Rom + ribbon tessellation), `spatial.rs` (Quadtree culling), `eraser.rs` (precision segment-splitting / whole-stroke / highlighter-only), `gestures.rs` (hold-to-snap shapes, scribble-to-erase, circle-to-lasso), `lasso.rs`, `pdf_io.rs` (PDF import & Vector PDF Bezier curve export), `audio.rs` (WASAPI audio-synced ink), `intelligence.rs` (on-device math solver, Smart Ink clustering, mind maps, quiz/flashcard generator), `undo.rs`
- `src/ui/` — `theme.rs`, `icons.rs`, `state.rs`, `library_view.rs`, `toolbar_view.rs`, `sidebar_view.rs`, `canvas_view.rs`, `study_view.rs`

## Credits

- `src/engine/fuzzy.rs` and the straight-line fit in `src/engine/gestures.rs` are ports of algorithms from
  [viveNotes](https://github.com/AquilaIgnis/viveNotes) (`FuzzyMatcher`, `StraightLineFit`), used with the
  author's permission. viveNotes is under the Source First License 1.1; keep this notice and respect its terms.
- `src/engine/math.rs`, the dark-paper ink adaptation (`RgbaColor::adapt_for_dark`), the SVG exporter idea
  (`src/engine/svg_io.rs`), library backup and the rectangle-lasso / strike-through / Konami features come from
  the nebo-rs project (MIT licence) and were adapted to NoteSys.

## Pencil engine (`src/engine/graphite.rs`)

Pencils are stamped, not ribboned: a soft graphite footprint is laid along the path with the
spacing, jitter, scatter and pressure/speed/tilt curves of the Procreate brushes
(STAEDTLER Tradition HB / 6B, FABER-CASTELL Polychromos), accumulated into a coverage buffer, then
gated by page-fixed paper grain (`assets/brushes/*_grain.png`). Light pressure leaves speckle,
heavy pressure fills the tooth. `Stroke::pencil_grade` selects HB / 6B / Coloured (old files load
as HB). Preview sheet: `PENCIL_SHEET=out.png cargo test pencil_sheet -- --ignored`.

## Password locking (`src/model/lock.rs`)

A locked `.notes` file is the normal ZIP inside an authenticated envelope: Argon2id (64 MiB, 3
passes) derives a key, ChaCha20-Poly1305 encrypts the whole archive, and the KDF parameters and
salt are bound in as associated data. Nothing about a locked notebook (pages, ink, assets,
thumbnails, page ids) is readable from the file, and the plaintext library index stores no search
text or thumbnail for it. There is no recovery path for a forgotten password. Keys live in memory
only; saves re-encrypt automatically with a fresh nonce. Library context menu: Lock with Password,
Change Password, Remove Password, Lock Now.

## Procreate brushes (`src/engine/procreate.rs`, `src/model/brushes.rs`)

Import `.brush` and `.brushset` files from the Pencil tool's popover (or drop them on the window).
`Brush.archive` (an NSKeyedArchiver plist) is decoded and mapped onto the stamp engine: spacing,
jitter, scatter, pressure size/opacity curves, speed and tilt response, stamp shape bitmap with
rotation, paper grain with depth/scale/movement, and the Apple Pencil taper set. Textures are
shrunk on import. Imported brushes live in `<app data>/brushes/` and are embedded in any
notebook whose strokes use them, so notebooks look identical on other computers. Not mapped:
colour dynamics, blend modes, smudge/wet-mix, pressure smoothing.
Preview every brush in a file: `BRUSH_FILES=a.brush:b.brushset BRUSH_SHEET=out.png cargo test brush_sheet -- --ignored`.
Built-ins: HB, 6B, Coloured, Crayon, Watercolour.

## Master password (`src/model/masterlock.rs`)

One master password protects every locked notebook, as in the reference flow: create it the first
time you choose Add Lock (Password, Repeat, optional Hint), unlock per notebook, Remove Lock needs
the password, Change Password re-encrypts every locked notebook, Delete Password unlocks them all
first (and is refused if any cannot be opened). The hint is shown only after 3 failed attempts.
Privacy settings (auto-lock after N minutes, default 2; hide locked notebooks from search; blur
them in the library) live in `lock.json` next to a verifier, never the password itself.
See `GOODNOTES-UI-SPEC.md` for the screen-by-screen reference.

## Local Intelligence, OCR & TTS

All text recognition (`apex-ocr-core`), speech synthesis (`engine::tts`), math solving (`engine::math`, `engine::intelligence`), flashcards, mind maps, and task/calendar `.ics` extraction run 100% locally on your device.

## Workspace layout

* `src/` — the NoteSys desktop application (crate `notesys`, egui/eframe + Windows native pen/Mica).
* `crates/notesys-core` — the UI-independent document model and engine (compiles shared source files by path).
* `crates/notesys-setup` — Windows installer/uninstaller stub (`NoteSys-Setup.exe`).
* `crates/notesys-pack` — packs the compressed `notesys.exe` payload onto the setup executable (`notesys-pack.exe`).

## Skykeep local library

In Knowledge → Skykeep, **Open Skykeep library…** opens an existing Windows Skykeep
account's `library.db` directly using Windows SQLite. Refresh re-reads the local
database. NoteSys uses a read-only connection and supports common Notes, Reminders,
Calendar and Contacts table names. This view shows cached rows. It does not run
Skykeep's account sync, edit its records, or expand recurring events. Library
schemas with different tables can use the existing Skykeep connection or JSON
snapshots. Drive and Photos use their respective local folders.
