# NoteSys v0.5.0 NSM UI — Four-Library UI Parity Matrix

This matrix tracks selected working NoteSys workflows. The [public catalog snapshot](UI_PARITY_CATALOG.csv) has one row per distinct link found in the four component indexes on 5 December 2026. It records direct source evidence and Windows verification separately. Run `python3 tools/audit_ui_parity.py --require-full` to check the completion gate.

## Fusion update

| Reference pattern | NoteSys workflow | Implementation and open behavior |
| --- | --- | --- |
| Honest UI Pagination and Nexus UI Liquid Pagination | Notebook → Go to Page | The native page controls share semantic buttons, disabled boundary states, focus rings, and tactile feedback. The shared spring draws the liquid selection. Dragging scrubs and releases can fling a bounded distance. Compact widths use a dotted variant. Native gesture verification remains open. [Honest UI](https://www.honestui.com/docs/components/pagination) · [Nexus UI](https://www.nexus-ui.com/components/liquid-pagination) |
| BoardUI Date Picker | Knowledge date properties | A month grid uses the shared NoteSys buttons and supports typed ISO dates. Opening and dismissing the calendar preserves the field value. The focused calendar moves by day, week, or month. Windows screen-reader checks remain open. [BoardUI](https://www.boardui.com/components) |
| BoardUI Data Grid | Knowledge tables | When pinning is on, the first data column is fixed on screen with the selection column. Headers, body, and totals use the same layout. Users can move the other columns with horizontal scrolling or the shared slider. Shift-arrow and Shift-click select cell ranges. Ctrl+C and Ctrl+V copy and paste validated TSV through the native clipboard. Native interaction verification remains open. [BoardUI](https://www.boardui.com/components/data-grid) |
| Kokonut UI Scroll Index | Notebook and PDF outline | A rail scrubs between actual outline sections and follows the active page. It has focused arrow and Home/End keys. Long outlines use a bounded number of rendered ticks. [Kokonut UI](https://kokonutui.com/docs/navigation/scroll-index) |
| Honest UI Resizable, spring motion, and NoteSys pane layout | Split workspace | A single splitter preserves the start ratio during a drag and offers focused arrow, Home, and End keys. The visual grip uses the shared spring and reduced-motion preferences. Nexus UI Jelly Splitter is an interactive bill-splitting component and remains a separate catalog row. [Honest UI](https://www.honestui.com/docs/components/resizable) · [Nexus UI](https://www.nexus-ui.com/components/jelly-splitter) |
| Shared focus, labels, and loading states | Canvas and shared actions | Shared buttons announce a label and draw disabled states. Unloaded notebook pages display a loading state. Ink operates on loaded pages, and a conflicted placeholder blocks a save that would replace the original. |

| Honest UI Preview Card | Command palette | Hover or keyboard-select a notebook result to preview its title and page count. Unlocked notes can show the cached cover. Locked notes show the title and a password-protected badge. [Honest UI](https://www.honestui.com/docs/components/preview-card) |
| Kokonut UI Synced Transcript | Notebook Audio drawer | Attach local SRT or WebVTT captions. Playback highlights and follows the active cue. Click a cue or inline timed segment to seek, and pause following to read elsewhere. Word-level timing is available when the caption file supplies those timestamps. [Kokonut UI](https://kokonutui.com/docs/media/synced-transcript) |

The four public indexes exposed 679 distinct catalog links. The source inventory records 616 source-backed workflow mappings (`0` unmapped) and 63 entries excluded by NoteSys's zero-AI requirement. A source mapping does not establish every reference variant. Public links can lead to premium pages. A Pro marker is recorded only when displayed in an index.

Native Windows DPI, keyboard, assistive technology, pen, and GPU verification are pending. The source keeps the existing release profile and lockfile. Linux verification uses the locked Rust workspace and the local ONNX Runtime shared library.

## Existing workflow inventory

Rows below group the existing components by workflow. They describe source integrations and pending verification.

---

## 1. Honest UI (`https://www.honestui.com/`)

| Component & Reference URL | Layout / Variants / States / Interaction | NoteSys Screen & Source Call Site | Status | Verification |
| --- | --- | --- | --- | --- |
| **Button & Link** (`/docs/component-guide`) | Primary / Secondary / Ghost / Danger, hover, `0.97` spring press, disabled, keyboard | `nsm::button` in `library_view.rs`, `sidebar_view.rs`, `text_editor.rs`, `notebook_open.rs`, `drafts_capture.rs`, `time_machine.rs`, `cloud_page.rs`, `look_page.rs`, `database.rs`, `sileo_toast.rs`, `canvas/editors.rs` | Implemented in workflow | Pending Windows check |
| **Field / Input / Validation** (`/docs/component-guide`) | Visible label, helper text, `Neutral`/`Valid`/`Invalid` border, inline error, preserves typed text | `nsm::field` in `library_view.rs` (New Notebook modal) + `look_page.rs` gallery | Implemented in workflow | Pending Windows check |
| **Dialog / Sheet** (`/docs/component-guide`) | Focused modal sheet, Escape dismiss, explicit destructive confirm | `surfaces::frame(..., Elevation::Sheet)` in `advanced_modals.rs`, `help_faqs.rs`, `drafts_capture.rs`, `time_machine.rs`, `settings.rs` | Implemented in workflow | Pending Windows check |
| **Command** (`/docs/component-guide`) | Search input, keyboard Up/Down/Enter/Escape, viewport-sized list, `scroll_to_me` | `src/ui/command_palette.rs` (borrowed `STATIC_COMMANDS`, early cap 16) | Implemented in workflow | Pending Windows check |
| **Empty** (`/docs/component-guide`) | Icon, concise heading, explanatory copy, recovery CTA | `nsm::empty_state` in `command_palette.rs`, `help_faqs.rs`, `time_machine.rs` | Implemented in workflow | Pending Windows check |
| **Badge / Status** (`/docs/component-guide`) | Honest `Idle`/`Loading`/`Success`/`Error` dot + tint (never fabricated) | `nsm::status_badge` in `toolbar_view.rs` (live Save status), `cloud_page.rs` (desktop sync), `database.rs` (selection count), `look_page.rs` gallery | Implemented in workflow | Pending Windows check |
| **Frame / Card / Separator** (`/docs/component-guide`) | 4-tier AMOLED/Light elevation, 1 px hairlines, optional dark top specular catchlight | `surfaces::frame`, `nsm::card` in `settings.rs` (Storage & Compression), `nsm::divider` across modals & Data Grid | Implemented in workflow | Pending Windows check |
| **Meter** (`/docs/component-guide`) | Threshold-colored progress meter (accent -> warning >=75% -> danger >=90%) | `nsm::meter` in `settings.rs` (Local Library Footprint) + `look_page.rs` gallery | Implemented in workflow | Pending Windows check |
| **Task Rows** (`/docs/ai` — non-AI task status pattern) | Explicit `Queued`/`Running`/`Done`/`Failed` row with optional Retry | `nsm::task_row` in `settings.rs` (Offline Math & Handwriting engine status) + `look_page.rs` gallery | Implemented in workflow | Pending Windows check |
| **Accordion / Collapsible** (`/docs/component-guide`) | Expand/collapse disclosure with morphing chevron | `src/ui/help_faqs.rs` (Morphicons chevron) & `look_page.rs` gallery header | Implemented in workflow | Pending Windows check |
| **Switch / Checkbox / Radio / Select / Combobox** (`/docs/component-guide`) | Shared Liquid Switch for immediate settings, checkbox for completion/selection, ComboBox for known lists | `widgets::switch`, `egui::ComboBox`, `widgets::LiquidSlider` (keyboard arrow/Home/End) across all screens | Implemented in workflow | Pending Windows check |
| **Toast** (`/docs/component-guide`) | Non-blocking feedback with dismiss & optional expand | `src/ui/sileo_toast.rs` (`close_button`, tactile Ghost More/Less) | Implemented in workflow | Pending Windows check |
| **Menu / Toolbar / Tabs** (`/docs/component-guide`) | Compact command menus, canvas toolbars, shared-context tabs | `toolbar_view.rs`, `text_editor.rs` (`Alt+1..=9` ribbon), `kokonut::smooth_tab` | Implemented in workflow | Pending Windows check |
| **Table & Kanban List** (`/docs/component-guide`) | Sortable/filterable virtualized table + drag-and-drop Kanban | `src/ui/database.rs` (`view_table` BoardUI Data Grid + Kanban view) | Implemented in workflow | Pending Windows check |
| **Resizable / Splitters** (`/docs/component-guide`) | Resizable split workspace & column resize seams | `src/ui/canvas/mod.rs` split pane + `src/ui/database.rs` draggable column seams | Implemented in workflow | Pending Windows check |
| **Avatar** (`/docs/component-guide`) | Circular photo or accent monogram + 1 px hairline ring | `src/ui/onboarding.rs::paint_avatar` in Library header & Settings Account | Implemented in workflow | Pending Windows check |
| **Carousel / Aspect Ratio** (`/docs/component-guide`) | Horizontal scrolling template cards with locked page aspect | `src/ui/library_view.rs` (Marketplace / Templates view) | Implemented in workflow | Pending Windows check |
| **Honest AI Suite** (`Chat Thread`, `Agent Handoff`, `Agent Screen`, `Thinking State`, `Tool Chips`, `Eval Compare`, `Web Preview`) (`/docs/ai`) | LLM chat & agentic tool UI | — | Outside scope (zero-AI rule) | N/A |
| **Marketing Sections / Shaders / Web Embeds** (`/`) | SaaS landing heroes & WebGL shaders | — | Outside scope (native desktop app) | N/A |

---

## 2. Nexus UI (`https://www.nexus-ui.com/components`)

| Component & Reference URL | Layout / Variants / States / Interaction | NoteSys Screen & Source Call Site | Status | Verification |
| --- | --- | --- | --- | --- |
| **Magnify Dock / Floating Dock** (`/components`) | Cursor-proximity spring magnification + active indicator dot | `nsm::tool_dock` in `src/ui/canvas/overlays.rs` (bottom-center 6-tool canvas dock) + gallery | Implemented in workflow | Pending Windows check |
| **Animated Odometer Countdown** (`/components`) | Per-digit spring rolling `MM:SS` / `HH:MM:SS` (snaps in reduced motion) | `nsm::odometer` in `src/ui/flight.rs` (live Focus Flight telemetry) + gallery | Implemented in workflow | Pending Windows check |
| **Liquid Gauge / Progress Bar** (`/components/category/dashboards`) | Spring-damped fluid fill with specular sheen | `nsm::liquid_progress` in `src/ui/knowledge_tasks.rs` (Today's progress) + gallery | Implemented in workflow | Pending Windows check |
| **Pulse Dashboard KPIs (Rolling Numbers)** (`/components/category/dashboards`) | Smooth rolling numeric KPI figures | `nsm::stat_card` (`RollingNumberState`) in `src/ui/study_view.rs` | Implemented in workflow | Pending Windows check |
| **Tactile Buttons** (`/components`) | `0.97` spring press scale, hover hairline lift, 4 variants | `nsm::button` across Library, Workspace, Modals, Data Grid | Implemented in workflow | Pending Windows check |
| **Dust Delete (Disintegration Undo)** (`/components`) | Particle disintegration visual feedback on deletion | `kokonut::DustDisintegration` in `src/ui/toolbar_view.rs` & `src/ui/motion_components.rs` | Implemented in workflow | Pending Windows touch/pen check |
| **File Upload / Drag & Drop** (`/components`) | Hover/drag-over highlight + click-to-browse | `nsm::dropzone` in `src/ui/library_view.rs` | Implemented in workflow | Pending Windows check |
| **Slosh / Wake Slider** (`/components`) | Velocity-reactive track wake + thumb expansion | `nsm::slosh_slider_demo` in `look_page.rs` gallery (production sliders uniformly use shared `widgets::LiquidSlider` per NoteSys design rule) | Gallery only (intentional) | Pending Windows check |
| **Context Menu** (`/components`) | Spring-animated right-click popover menu | `surfaces::Elevation::Popover` + `motion::pop_layer` in `library_view.rs` & canvas | Implemented in workflow | Pending Windows check |
| **World Map** (`/components/category/dashboards`) | Interactive world map for routes/pins | `src/ui/flight.rs` (Focus Flight world map) & `src/ui/knowledge_map.rs` (offline Natural Earth map) | Implemented in workflow | Pending Windows check |
| **Pro 294-Component Paid Catalog** (`Standing Calendar 3D`, `Pulse Monitor ECG`, `Spend Donut`, `Stock Line`, `Traffic Bars`, `Glow Dock`, `Orb Nav`, `Shaders`, `Login/Signup`, `Pricing`, `Testimonials`, `AI Components`) (`/components`) | Paywalled Nexus Pro ($49.99/yr / $79.99) & web marketing/AI components | — | Access blocked (Pro) / Outside scope | N/A |

---

## 3. Kokonut UI (`https://kokonutui.com/`)

| Component & Reference URL | Layout / Variants / States / Interaction | NoteSys Screen & Source Call Site | Status | Verification |
| --- | --- | --- | --- | --- |
| **Smooth Tab / Swipe Tabs** (`/docs/navigation/smooth-tab`) | Spring-sliding pill indicator, controlled index | `kokonut::smooth_tab` in `flight.rs`, `command_palette.rs`, `help_faqs.rs`, `knowledge3.rs`, `text_editor.rs` | Implemented in workflow | Pending Windows check |
| **Dynamic Text** (`/docs/texts/dynamic-text`) | Morph / decode text transition | `kokonut::dynamic_text` in `src/ui/text_editor.rs` (live word count) | Implemented in workflow | Pending Windows check |
| **Page Flip** (`/`) | Interactive spread page-flip reading view | `kokonut::page_flip_book` in `src/ui/text_editor.rs` (Read Mode, per-doc ID) | Implemented in workflow | Pending Windows check |
| **Apple Activity Rings** (`/`) | Multi-ring spring completion gauge | `kokonut::apple_activity_ring` in `src/ui/knowledge_tasks.rs` | Implemented in workflow | Pending Windows check |
| **Onboarding Checklist Ring** (`/docs/pro`) | Spring progress ring + `done/total` mono ratio | `nsm::checklist_ring` in `src/ui/knowledge_tasks.rs` + gallery | Implemented in workflow | Pending Windows check |
| **Hold Button** (`/`) | Press-and-hold radial fill for destructive confirmation | `kokonut::hold_button` in `src/ui/look_page.rs` ("Hold to reset look") | Implemented in workflow | Pending Windows check |
| **Settings Unsaved Changes Bar** (`/docs/pro`) | Live edit count + Revert / Save changes | `nsm::unsaved_bar` in `src/ui/look_page.rs` (real `Appearance` session diff) + gallery | Implemented in workflow | Pending Windows check |
| **Keycap Badge & Shortcuts Dialog** (`/docs/pro`) | Tactile shortcut keycaps + remappable shortcuts sheet | `kokonut::keycap_badge` in `command_palette.rs`, `help_faqs.rs`, `drafts_capture.rs`, `time_machine.rs`; remapper in `advanced_modals.rs` | Implemented in workflow | Pending Windows check |
| **Minimal FAQ** (`/docs/pro`) | Hairline searchable accordion FAQ | `src/ui/help_faqs.rs` | Implemented in workflow | Pending Windows check |
| **Slash Command Menu** (`/docs/pro`) | `/` block picker with keyboard Up/Down/Enter | `src/ui/blocks.rs` | Implemented in workflow | Pending Windows check |
| **Boarding Pass / Flight HUD** (`/`) | Route, gate, seat, countdown pass | `src/ui/flight.rs` (obsidian boarding pass + Focus Theater) | Implemented in workflow | Pending Windows check |
| **Radial Tool Picker & Canvas Toolbar** (`/docs/pro`) | Radial quick tool wheel + floating canvas dock | `src/ui/radial.rs` + `src/ui/canvas/overlays.rs` | Implemented in workflow | Pending Windows check |
| **Audio Player & Swatch Fan** (`/docs/pro`) | Audio playback bookmarks + color swatch picker | `src/ui/toolbar_view.rs` | Partial (waveform chapter scrubbing pending) | Pending Windows check |
| **AI Components & Paid Kokonut Pro Templates** (`AI Checkout`, `Receipt Printer`, `Agent Flow Hero`, `Dither Reveal`, `Storefront`, `Billing`, `Job Listing`, `Poll Card`) (`/`, `/docs/pro`) | Paywalled `kokonutui.pro` full-page SaaS & AI templates | — | Access blocked (Pro) / Outside scope | N/A |

---

## 4. BoardUI (`https://www.boardui.com/components`)

| Component & Reference URL | Layout / Variants / States / Interaction | NoteSys Screen & Source Call Site | Status | Verification |
| --- | --- | --- | --- | --- |
| **Sidebar** (`/components`) | Quick search `Ctrl+K`, 3 px active accent rail, tabular mono counters, account popover | `nsm::search_trigger` + `nav_item` in `src/ui/library_view.rs` | Implemented in workflow | Pending Windows check |
| **Settings Modal Pages** (`/components`) | Persistent left rail + 1 px hairline + scrollable body, auto-collapses `< 620 px` | `src/ui/settings.rs` | Implemented in workflow | Pending Windows check |
| **Command Palette** (`/components`) | `Ctrl+K`, borrowed fast search, Up/Down/Enter/Esc, keyboard legend footer | `src/ui/command_palette.rs` + `nsm::command_palette_footer` | Implemented in workflow | Pending Windows check |
| **Data Grid / Table** (`/components`) | Row virtualization (`show_rows`), arrow-key cell cursor, Shift-click range select, bulk actions, click-to-sort headers, quick filter, frozen first column with aligned headers and totals, draggable column resize seams, Calculate summary footer | `src/ui/database.rs::view_table` | Implemented in workflow | Pending Windows check |
| **Breadcrumb** (`/components`) | Interactive ancestor trail with vector chevrons | `nsm::breadcrumb` in `src/ui/library_view.rs` (nested folders) + gallery | Implemented in workflow | Pending Windows check |
| **File Upload / Dropzone** (`/components`) | Drag-over accent state + click-to-browse | `nsm::dropzone` in `src/ui/library_view.rs` (OS drag-over + empty home) + gallery | Implemented in workflow | Pending Windows check |
| **Stat Cards & Stage Bars** (`/components`) | Rolling KPI cards + multi-segment stage bar | `nsm::stat_card` & `stage_bar` in `src/ui/study_view.rs` + gallery | Implemented in workflow | Pending Windows check |
| **Button Group / Segmented Control** (`/components`) | Fused selectable button strip | `nsm::button_group` in `src/ui/settings.rs` (Theme Auto/Light/Dark) + gallery | Implemented in workflow | Pending Windows check |
| **Close Button** (`/components`) | Tactile 28×28 vector `×` | `nsm::close_button` in `advanced_modals.rs`, `help_faqs.rs`, `drafts_capture.rs`, `time_machine.rs`, `sileo_toast.rs` | Implemented in workflow | Pending Windows check |
| **Icon Button** (`/components`) | Square icon-only action button (`Sm`/`Md`/`Lg`) | `nsm::icon_button` in `src/ui/toolbar_view.rs` (New Quick Tab) + gallery | Implemented in workflow | Pending Windows check |
| **Divider** (`/components`) | Single / centered-label hairline divider | `nsm::divider` in `advanced_modals.rs`, `help_faqs.rs`, `drafts_capture.rs`, `time_machine.rs`, `command_palette.rs`, `database.rs` | Implemented in workflow | Pending Windows check |
| **Typography Scale (`Display`/`Title`/`Headline`/`Body`/`MonoCaption`)** (`/components`) | 5-step scale mapped to `NoteSysSans` & `JetBrainsMono` | `nsm::role_font` (`TypeRole`) in `study_view.rs` & shared theme helpers | Implemented in workflow | Pending Windows check |
| **Avatar / Badge / Input / Progress / Toast** (`/components`) | Monogram avatar, status pills, validated inputs, meters, toasts | `onboarding::paint_avatar`, `nsm::field`, `meter`, `status_badge`, `sileo_toast.rs` | Implemented in workflow | Pending Windows check |
| **Date Picker / Color Picker** (`/components`) | Color swatches and date calendar with ISO input | `toolbar_view.rs` color picker and `database.rs` date field | Implemented in workflow | Pending Windows check |
| **Input OTP / Social Buttons / Pro Charts (19 charts) / Pro Templates (10 AI/Finance/Medical templates)** (`/components`) | Paid BoardUI Pro charts/templates & web OAuth/OTP screens | — | Access blocked (Pro) / Outside scope | N/A |
