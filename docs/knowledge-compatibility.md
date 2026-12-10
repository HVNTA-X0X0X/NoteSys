# Offline Knowledge Compatibility

NoteSys brings handwritten notebooks, structured knowledge pages, relational databases, and local Markdown vaults together in one offline-first workspace. Open **Knowledge → Local vault** (`src/ui/knowledge_vault.rs`) to work directly with your Markdown files on disk—no proprietary lock-in and no network dependency.

## Local Markdown Vault & Bases

Open a `.base` file from the vault file tree or expand **Base results** in Reading mode. NoteSys reads both fenced `base` blocks and embedded `![[Example.base]]` references.

- **Views & grouping:** Table, list, cards, and Kanban layouts share the same saved filters, sort keys, display properties, and formulas. Kanban reads `groupBy` and `groupOrder` (using `null` for the empty group).
- **View summaries:** Supports counts, unique values, sums, averages, median, minimum, maximum, range, and custom expressions over `values`, computed over the rows shown after filtering and limits.
- **Properties & bulk edits:** The property browser lists YAML frontmatter keys and usage counts. Bases table cells edit simple YAML properties inline, and dragging a Kanban card updates its grouped property. **Rename…** and **Set value…** update matching notes with key-collision checks while preserving complex multi-line YAML in the Markdown editor.

## Tasks Queries

Reading mode renders fenced `tasks` blocks directly from Markdown checkboxes in the mounted vault:

- Supports `done`, `not done`, due-date comparisons and inclusive ranges, description and path filters, due-date sorting, grouping by folder or file, result limits, and display options for task counts and due dates.
- Clicking a result opens its source note; toggling a checkbox writes directly back to the source Markdown file.

## Knowledge Pages, Blocks & Formulas

Inside **Knowledge → Pages & Blocks** (`src/ui/blocks.rs`) and **Databases** (`src/ui/database.rs`):

- **Block picker:** Insert headings, numbered/bulleted lists, quotes, dividers, LaTeX equations, bookmarks, tables of contents, audio/PDF/image/video blocks, **Link to page** (resolved by stable page ID), and **Breadcrumb** ancestor trails. Keyboard Up/Down and Enter navigate and insert blocks.
- **Formula engine (`src/engine/formula.rs`):** Supports `lets`, `findIndex`, `flat`, `slice`, `substring`, `test`, `match`, `repeat`, `median`, date ranges, calendar month/year adjustments, ISO weeks, quarter arithmetic, day-of-month extraction, row IDs, UTC timestamps, clock units, date/number formatting, and Rust-syntax regex `replace` / `replaceAll`.
- **Relational databases:** Supports row templates, parent/dependency links, nested filter groups, rollups, relations, and configurable table-row buttons (checkbox toggle or template creation).
- **Media blocks:** Image and file blocks store bytes inside the NoteSys archive with inline previews and lossless export of original bytes. Audio blocks play WAV attachments, PDF blocks preview page 1, and video blocks play local MP4, MOV, WebM, MKV, or AVI files when FFmpeg is on `PATH` or beside `NoteSys.exe`.

## Offline Maps, Dataview & Sandboxed Plugins

- **Offline Map views (`type: map`):** Uses the bundled Natural Earth world overview out of the box with zero tile servers. Optional vault-relative XYZ tile pyramids (`mapTiles` and `mapTilesDark`) provide custom high-resolution light/dark tiles:

```yaml
views:
  - type: map
    coordinates: location
    mapTiles: atlas/{z}/{x}/{y}.png
    mapTilesDark: atlas-dark/{z}/{x}/{y}.png
```

- **Dataview & DataviewJS (`src/engine/dataview.rs`, `src/engine/knowledge_js.rs`):** Reading mode runs common `TABLE` and `LIST` queries with boolean `FROM` (`#tag`, quoted folders, `[[links]]`, `AND`, `OR`, `NOT`, parentheses), `FLATTEN` aliases, filters, sorting, grouping, limits, and calculated columns. Clicking **Run DataviewJS** executes fenced `dataviewjs` blocks inside a resource-bounded QuickJS host supporting `dv.pages()`, `dv.pages().file.tasks`, `dv.taskList`, `dv.io.load`, `dv.io.csv`, and `dv.io.normalize`.

```dataviewjs
dv.table(["Title", "Status"],
  dv.pages("#school").sort(p => p.file.name)
    .map(p => [p.file.name, p.status]));
```

- **Local CommonJS plugins (`Run local plugin…` / `Choose Bases layout plugin…`):** Loads compatible Obsidian plugin entrypoints (`main.js`) inside QuickJS with a 256 KB script cap, 32 MB memory cap, 160 ms interrupt deadline, path-traversal blocking, and an explicit **Safe Mode** toggle. Commands that edit Markdown produce a reviewable **Proposed Markdown** diff before applying to the draft.

```js
module.exports = class extends require("obsidian").Plugin {
  onload() {
    this.registerBasesView("reading-list", {
      render(rows, dv, layout) {
        layout.button("Show titles", "show-titles");
        if (layout.action === "show-titles") {
          dv.list(rows.map(row => row.title));
        }
      }
    });
  }
};
```

> **Scope note:** QuickJS executes a bounded offline snapshot of the vault. Browser DOM APIs, Electron/Node.js modules, persistent third-party plugin views, and unlisted Notion/Dataview methods remain outside the supported subset.

## Knowledge 3.0 & Vault Workspace

- **Knowledge → Markdown vault:** Folder tree, note tabs, accent-colored tags and links, **Note details** (outgoing links, backlinks, tags), side-by-side **Graph**, and indexed vault search supporting quoted phrases, `OR`, exclusions, and `file:`, `path:`, `content:`, `tag:`, `line:`, and `section:` operators.
- **Knowledge 3.0 tabs (`src/ui/knowledge3.rs`):** Built-in native tabs for **3D Universe**, **3D Brain**, **Daily Journal**, **Edgeless Canvas**, and **Visual Tile Boards**, all sharing the same local notebook and vault data with zero external services.
