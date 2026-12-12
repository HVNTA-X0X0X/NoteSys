# Offline Design Intelligence & Implementation Mapping

> Per `NoteSys_Offline_Design_and_Competitor_Specification.md` Section 1, the design skills and 8 visual references were supplied as an authoritative offline brief. External websites were not fetched in this sandbox; all design principles were translated directly into native Rust code.

| Reference | Core Principle Translated | Native Rust Implementation in NoteSys |
| --- | --- | --- |
| **Taste Skill** | Intentional product identity, canvas-first editor, distinct layouts per module | `docs/PRODUCT.md`, `crates/notesys-design-system/src/tokens.rs` |
| **Impeccable** | Repeatable local design audit (contrast, hard-coded colour budget, icon consistency) | `src/ui/design_check.rs::impeccable_design_system_contrast_and_color_budget`, `docs/DESIGN_AUDIT.md` |
| **Unslop** | Remove generic sparkles, unstyled buttons, placeholder stubs | Fixed 13 `IconKind::Sparkles` usages & sidebar button in `library_view.rs`; `anti_slop_and_icon_semantics_guard` |
| **Slidshift** | 12 coordinated layout presets with consistent margins & hierarchy | `crates/notesys-design-system/src/layouts.rs` (`LayoutPreset::ALL`) |
| **Typogram** | Reusable document text styles, OpenType flags, tabular numerals | `crates/notesys-design-system/src/layouts.rs` (`TextStyleSheet`) + `numbers.rs` |
| **Shotreel** | Keyframe animation timeline & stroke replay isolated from routine editing | `crates/notesys-design-system/src/timeline.rs` (`Timeline`, `Track`, `Transform2D`) + `smart_ink::replay_progress_at_ms` |
| **Fudge** | Explicit local design specs bound to centralized Rust tokens | `docs/{PRODUCT,COMPONENTS,DESIGN_AUDIT}.md`, `DESIGN.md`, `crates/notesys-design-system/` |
| **Neat Icons** | Unified 24×24 mask grid, stroke-weight rules, optical play offset | `src/ui/design_check.rs::every_icon_is_drawn_to_the_family_rules`, `tokens::icon_size` |
| **MotionSites** | Frame-rate-independent analytical springs, snappy timing, zero idle loops | `crates/notesys-design-system/src/motion.rs`, `src/ui/motion.rs` |
| **DesignBookmark** | Offline searchable/deduplicated local resource catalog | `crates/notesys-design-system/src/resources.rs` (`ResourceCatalog`) |
| **DjectStudio** | Unified product cohesion across library, editor, Studio, utilities, Skykeep | Shared `notesys-design-system` tokens + sidebar nav unification |
