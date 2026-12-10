# NoteSys UX Psychology & Design Laws

Contextual mapping of Section 17 & 18 laws to concrete NoteSys code:

| Principle | Concrete Application in NoteSys |
| --- | --- |
| **Tesler's Law** | Sensible defaults in `src/appearance.rs`, `src/ui/skykeep_sqlite.rs` (automatic local calendar/reminder list creation under Skykeep 0.1.47 FK constraints), and `src/ui/knowledge_vault.rs` (automatic `.obsidian/plugins` discovery & `.obsidian/bookmarks.json` sync). |
| **Fitts's Law** | `Density::min_hit_target_px()` enforces >= 32 px desktop and >= 44 px touch targets; primary tools (pen, eraser, undo/redo, sidebar nav) sit at fixed edges with full-row hit regions (`sidebar_nav_item` fix in `src/ui/library_view.rs`). |
| **16px Rule** | `typography::PROSE_BASE = 16.0` for reading/editing prose, with compact `12.0–13.5` desktop metadata/toolbar text respecting OS DPI and UI scale (85%–150%). |
| **Law of Proximity & Common Region** | 4 px spacing grid (`spacing::XS..XXL`), grouped `widgets::group` containers without wrapping every single label in nested cards. |
| **Miller's & Hick's Law** | Categorized Utilities launcher (`All`, `Files & images`, `Colour & design`, `Text`, `Developer`, `Data & web`), searchable command palette, and collapsible inspectors. |
| **Serial Position & Jakob's Law** | Standard desktop shortcuts (`Ctrl+S`, `Ctrl+O`, `Ctrl+F`, `Ctrl+Z/Y`) and consistent top/left navigation ordering. |
| **Goal Gradient & Doherty Threshold** | Truthful progress feedback and background worker threads for vault scans, OCR, file conversions, and Skykeep reads; zero fabricated progress bars. |
| **Postel's Law** | `skykeep_sqlite.rs` reads both Skykeep 0.1.47 sequential `Run` arrays and offset-based runs while strictly refusing edits that would corrupt embedded attachments or binary blobs; `dataview.rs` accepts case-insensitive boolean `FROM` and `FLATTEN` clauses. |
| **4:5:1 Rule** | Not enforced mechanically; no unverified ratio is invented (per Section 17). |
| **Numerical Presentation** | `notesys_design_system::numbers` enforces consistent decimals, explicit units (`KiB`/`MiB`/`%`), locale grouping (`EnUs`, `DeCh`, `DeDe`, `FrCh`), and fixed-width tabular timers (`MM:SS` / `HH:MM:SS`). |
