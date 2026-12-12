# NoteSys Master & Offline Specification — 9-Stage Verification Ledger

Per Section 18 of `NoteSys_Offline_Design_and_Competitor_Specification.md` and Section 28 of `NoteSys_Master_Specification.md`, every verification stage is tracked independently and honestly.

## 9-Stage Status Matrix

| Stage | Status | Details |
| --- | --- | --- |
| 1. **External Research Availability** | **Blocked (Offline Sandbox)** | Firecrawl and live web access unavailable; authoritative offline specification used as design/product reference; zero fabricated reviews or URLs. |
| 2. **Local Source Inspection** | **Completed** | Audited all 187 Rust files (`107,929` lines) in NoteSys plus `Skykeep-0.1.47.zip` (`schema.rs`, `notes.rs`, `reminders.rs`, `calendar.rs`, `contacts.rs`, `ckdocument.rs`). |
| 3. **Design Interpretation** | **Completed** | Created `docs/PRODUCT.md`, `docs/COMPONENTS.md`, `docs/DESIGN_AUDIT.md`, `docs/design/*`, and `docs/research/*` mapped to concrete Rust tokens and engines. |
| 4. **Implementation** | **Partial (Core Engines & Audits Shipped; Iced/WGPU Backend Pending Cargo Resolution)** | Implemented `crates/notesys-design-system` (`tokens`, `numbers`, `motion`, `layouts`, `timeline`, `resources`), `crates/notesys-renderer` (`viewport`, `dirty`, `tiles`, `commands`), `src/engine/smart_ink.rs`, `src/engine/provenance.rs`, Freenotes study layers (`src/model/layers.rs`), RemNote FSRS v4 (`src/model/library.rs`), Skykeep 0.1.47 `library.db` parity (`src/ui/skykeep_sqlite.rs`, `src/ui/productivity.rs`), Obsidian/Dataview/Notion/DelphiTools offline parity, hot-path zero-alloc ink & Rayon vault indexing, and automated Impeccable/Unslop checks (`src/ui/design_check.rs`). |
| 5. **Compilation** | **Untested (No `rustc`/`cargo` in Sandbox)** | Static delimiter/syntax verification and symbol/field cross-checks passed on all modified/new `.rs` files; `cargo check --workspace` must be executed locally. |
| 6. **Automated Testing** | **Untested (Requires Local Cargo)** | Unit tests written for every new module (`notesys-design-system`, `notesys-renderer`, `smart_ink`, `provenance`, `layers`, `library::fsrs_tests`, `skykeep_sqlite`, `knowledge_js`, `dataview`, `formula`, `mounted_vault`, `vault_search`, `design_check`). Run `cargo test --workspace`. |
| 7. **Native Visual Verification** | **Blocked (No Windows GPU/Display)** | Screenshot matrix (`1280×720`..`3840×2160` at `100%`..`200%` DPI) must be captured natively on Windows. |
| 8. **Performance Measurement** | **Blocked (Requires Release Build)** | `src/bench.rs`, `hyperfine`, `cargo flamegraph`, and `dhat` measurements pending on Windows (`cargo build --profile perf`). |
| 9. **Real Hardware Testing** | **Blocked (Requires Stylus Hardware)** | Windows Precision Pen 2 (Wacom AES 2.0) pressure, tilt, barrel button, hardware eraser, and palm rejection pending on target Lenovo Yoga 7 2-in-1. |

## Explicit Remaining Architectural Work
1. **Phase 2 Completion:** Extract remaining Egui types (`egui::Pos2`, `egui::Event`, `epaint::Mesh`) out of `src/engine/{pen,input,inkraster,smoothing,inkcache,asyncload,pdf_view}.rs` into thin UI adapter shims.
2. **Phase 3 & 4 (Iced + WGPU):** On a networked dev machine with Cargo, add `iced`, `wgpu`, and benchmark `vello` vs. `lyon` + `kurbo` to implement `notesys_renderer::commands::RendererBackend` inside an Iced custom shader widget sharing a single `wgpu::Device`.
3. **Phase 5 (`notesys-text`):** Build the dedicated incremental rich-text layout crate (Ropey + Cosmic Text / Parley + Glyphon) for multi-page automatic pagination, BiDi, IME, and tables without full reflow per keystroke.
4. **UI Wiring for New Engines:** Surface UI toolbar actions for `smart_ink` (insert space, straighten line, audio tap-to-seek replay), `layers::apply_study_layer_preset` / `set_answer_layers_visible`, `provenance` (supertag picker, research synthesis export), and FSRS mode toggle in `src/ui/study_view.rs`.

## Build & Verification Commands (Windows)
```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --profile perf
```
