# Automated Test Results (`v3.7.0-rc.1`)

- **Status:** **Unexecuted in sandbox** (no Rust compiler available).
- **New & Expanded Regression Tests Added in Source:**
  - `src/engine/knowledge_js.rs::dataviewjs_data_array_methods_never_recurse_and_handle_edge_cases`
  - `src/engine/smart_ink.rs::tests::*` (handwriting line-detection edge cases, locked-layer space insertion, baseline straightening, vector transforms, audio seek/replay)
  - `src/model/layers.rs::tests::study_layer_preset_hides_and_reveals_answers_non_destructively`
  - `src/model/library.rs::fsrs_tests::fsrs_scheduler_grows_stability_handles_lapses_and_detects_source_edits`
  - `src/engine/provenance.rs::tests::*`
  - `src/ui/skykeep_sqlite.rs::tests::*`
  - `src/ui/design_check.rs::*`
- **Required Execution Command:**
```powershell
cargo test --workspace --locked
cargo test --workspace --release --locked
```
