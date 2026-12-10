# NSM UI — Shared Design System

**NSM UI** fuses **Honest UI**, **Nexus UI**, **Kokonut UI**, and **BoardUI** into **one single, deeply interlaced NoteSys-native Rust/`egui` UI architecture** (`crates/notesys-design-system/src/nsm.rs` + `src/ui/nsm/mod.rs`).

## Shared controls and interaction patterns
Shared controls use common surface, focus, and spring helpers (`paint_ns_surface` + `paint_focus_ring` + `SpringState`):

| Unified Primitive (`nsm::*`) | How the 4 Pillars Interlace Inside One Control |
| --- | --- |
| `button`, `icon_button`, `close_button` | Honest semantic variants & 2 px focus ring + Nexus `0.97` spring press + Kokonut 1 px hairline & dark top specular catchlight + BoardUI `Sm`/`Md`/`Lg` 4 px grid sizing |
| `nav_item` | BoardUI 3 px active rail & tabular mono counter + Nexus spring-animated rail height & press scale + Kokonut specular active surface + Honest focus ring |
| `button_group` & `tabs` | BoardUI fused track + Kokonut inverse-contrast swipe pill & dark specular catchlight + Nexus closed-form `SpringSpec::QUICK` glide + Honest Left/Right keyboard navigation & focus ring |
| `status_badge`, `task_row`, `meter` | Honest truthful `ControlStatus` (zero fabricated progress, zero AI branding) + live breathing dot on `Loading` (respects reduced motion) + Kokonut 1 px tinted hairline + BoardUI tabular mono |
| `dropzone`, `search_trigger`, `field` | BoardUI layout & `[Ctrl+K]` keycaps + Nexus spring hover glow & press scale + Kokonut `paint_ns_surface` hairline & specular rim + Honest `FieldValidity` helper/error cues & focus ring |
| `unsaved_bar`, `stat_card`, `odometer`, `tool_dock`, `liquid_progress`, `checklist_ring`, `activity_ring`, `stage_bar`, `page_flip`, `hold_button` | Single spring-settlement engine (0 idle GPU wakeups), dark specular catchlights, tabular `JetBrainsMono` readouts, and strict 4 px concentric geometry |

See [`docs/UI_PARITY_MATRIX.md`](UI_PARITY_MATRIX.md) for the workflow coverage matrix, known catalog gaps, and Windows verification status.
