# Third-Party Notices

NoteSys is licensed under the MIT License (see `LICENSE`). It incorporates or depends on the following third-party software and assets:

## Adapted Components

- **viveNotes (`FuzzyMatcher`, `StraightLineFit`)** — Adapted with the author's permission under the Source First License 1.1 in `src/engine/fuzzy.rs` and `src/engine/gestures.rs`.
- **nebo-rs** — MIT License. Informed math recognition (`src/engine/math.rs`), dark-paper ink adaptation (`RgbaColor::adapt_for_dark`), SVG export (`src/engine/svg_io.rs`), library backup (`src/model/backup.rs`), and rectangle-lasso utilities.

## Bundled Fonts & Icons

- **JetBrains Mono (`assets/fonts/JetBrainsMono.ttf`)** — SIL Open Font License 1.1.
- **NoteSys Sans (`assets/fonts/NoteSysSans-Regular.ttf`, `NoteSysSans-SemiBold.ttf`)** — Bundled UI typeface.
- **Dooicons & NoteSys SVG Icon Pack (`assets/icons_dooicons/`, `assets/icons_notesys/`)** — Bundled vector UI icons.

## Optional Runtime Components (When Packaged with `-RuntimeDir`)

- **ONNX Runtime** — MIT License (`ONNX-Runtime-LICENSE.txt`, `ONNX-Runtime-ThirdPartyNotices.txt`).
- **DirectML** — Microsoft DirectML Redistributable License (`DirectML-LICENSE.txt`, `DirectML-ThirdPartyNotices.txt`).

## Major Rust Crate Dependencies (`Cargo.toml`)

- `eframe` / `egui` (`0.31`) — MIT / Apache-2.0
- `serde`, `serde_json`, `serde_yaml`, `uuid`, `chrono`, `thiserror`, `regex`, `url` — MIT / Apache-2.0
- `zip`, `flate2`, `crc32fast`, `lzxc`, `lzxd`, `image`, `resvg`, `ttf-parser`, `lopdf`, `hayro` — MIT / Apache-2.0 / MPL-2.0
- `argon2`, `chacha20poly1305`, `sha2`, `getrandom`, `zeroize` — MIT / Apache-2.0
- `ort` (`2.0.0-rc.15`), `rquickjs` (`0.11`), `cpal`, `hound`, `rfd`, `arboard`, `dirs`, `tempfile`, `rayon`, `rustc-hash`, `smallvec`, `roxmltree`, `plist`, `csv`, `calamine`, `pulldown-cmark` — MIT / Apache-2.0
- `windows` (`0.58`), `windows-sys` (`0.59`), `raw-window-handle` (`0.6`) — MIT / Apache-2.0
