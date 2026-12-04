# Text recognition (OCR)

`src/ocr` reads printed text, math formulas, and handwriting from pictures, scanned pages, and PDF pages entirely on-device using `apex-ocr-core` (`crates/apex-ocr-core`).

Choose **Recognize Text (OCR)** in the Pages panel's page menu or **Smart Tools > OCR & Scan to Note**; recognized lines become searchable (`SearchSource::OcrSpan`), produce structured Markdown (`apex_ocr_core::export::page_to_markdown`), and are saved inside the `.notes` archive.

## Architecture

* **Engine (`apex-ocr-core`):** Hybrid ONNX Runtime pipeline (DirectML iGPU + CPU fallback, `HardwareBackend::Auto`) with deterministic preprocessing, DBNet text detection, CTC line recognition, layout-to-Markdown reconstruction, SymSpell English repair, and optional offline math/handwriting escalation.
* **Trait & Service Boundary (`src/ocr/mod.rs`):**
  * `OcrBackend` trait (`recognize_page`, `unload_if_idle`, `unload`, `backend_name`) with `ApexOcrBackend` for production and clean dependency injection in tests.
  * `OcrServiceError` (`thiserror::Error`) propagating `Cancelled`, `TimedOut`, `EmptyInput`, `MissingModels`, `Render`, `Image`, and `Core(OcrError)` explicitly.
  * `OcrCoordinator` runs a dedicated `"notesys-apex-ocr"` background worker thread that renders the page off the UI thread, cancels superseded jobs immediately via `CancelToken`, enforces per-job wall-clock timeouts, unloads ONNX sessions after idle inactivity, and joins cleanly on `Drop`.
* **Model Directory Resolution:** `NOTESYS_OCR_MODEL_DIR` -> `<app_data_dir>/ocr/models` -> `apex_ocr_core::models::default_model_dir()` (`%LOCALAPPDATA%\apex-ocr\models`), configurable and downloadable from **Settings > Handwriting Recognition**.

## v3.7.0-rc.6 Apex OCR Upgrades
* **KV-Cached Vision Seq2Seq (`seq2seq.rs`, `models.rs`):** Auto-detects `past_key_values.*` / `use_cache_branch` merged ONNX decoders (including `Xenova/trocr-base-handwritten` `decoder_model_merged_quantized.onnx`), eliminating O(N^2) autoregressive recomputation.
* **Batched Angle Classification (`inference.rs`):** Runs `cls.onnx` in chunks of 16 via zero-copy `TensorRef` views.
* **Perspective Homography Unwarping (`dbnet.rs`):** Replaces affine quad warping with an exact 8-DOF projective homography for skewed camera photos and curved book pages.
* **Upgraded Math Detection & LaTeX Repair (`layout.rs`, `seq2seq.rs`, `escalate.rs`):** Detects calculus, trig, chemistry reactions, LaTeX commands, and stacked multi-line fractions/equations, merges stacked formula rows before Pix2Text MFR escalation (192-token budget), and normalizes/balances LaTeX operators and braces.
* **Multilingual OCR & Language-Aware SymSpell (`spell.rs`, `models.rs`, `lib.rs`, `src/ocr/mod.rs`):** Expanded to 48+ PP-OCRv5 language mappings, added Unicode-aware EN/STEM, DE, FR, ES, and combined Latin dictionaries (safely disabled for CJK/Arabic/Cyrillic/Greek/Indic/Thai), and auto-prefers installed `latin` pack under "Auto Detect".

## v3.7.0-rc.9 Omni-Language & All-Math Upgrades
* **All World Languages & Scripts:** 11 global ONNX script packs (50+ languages across PP-OCRv5 & PP-OCRv3), 42 UI language choices + automatic multi-script fallback, RTL visual-to-logical BiDi reordering (Arabic/Persian/Urdu/Hebrew), and one-click pack & model installers in Settings.
* **All Types of Math & STEM (`math.rs`, `FormulaNetSession`, `escalate.rs`, `layout.rs`, `export.rs`):** Single-graph `PP-FormulaNet_plus-M` ONNX engine + `Pix2Text MFR 1.5` + deterministic canonical LaTeX fallback covering Algebra, Calculus/ODEs/PDEs, Matrices/Determinants/Piecewise/Aligned Systems, Set Theory & Logic, Probability & Statistics, Trigonometry, Chemistry, Physics, Geometry, and automatic inline `$...$` math wrapping.
