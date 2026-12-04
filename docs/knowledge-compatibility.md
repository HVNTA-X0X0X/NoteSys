# Offline Knowledge compatibility

Open **Knowledge → Local vault** to work with the original Markdown files.
Open a Base directly from the file list or expand **Base results** in Reading
mode. NoteSys reads both fenced `base` definitions and embedded
`![[Example.base]]` references.

## Bases

Table, list, cards, and Kanban layouts use the same saved filters, sort keys,
display properties, and formulas. Kanban needs a `groupBy` property.
Use `groupOrder` to choose and order groups. Use `null` for the empty group.
View summaries support counts, unique values, sums, averages, median, minimum,
maximum, range, and custom expressions over `values`. Summary totals use the
rows displayed after filtering and limiting the results.

## Tasks queries

Reading mode renders existing `tasks` code blocks directly from the vault's
Markdown checkboxes. It supports `done`, `not done`, due-date comparisons and
inclusive ranges, description and path filters, due-date sorting, grouping by
folder or file, result limits, and display options for task counts and due dates.
Click a result to open its note. The checkbox updates the source Markdown.

This is a native implementation of that subset of Tasks queries.

## Knowledge pages

Use the block picker to add numbered lists, quotes, dividers, LaTeX equations,
bookmarks, and a table of contents for headings on the same page. **Link to
page** opens another page in the notebook by its stable ID. **Breadcrumb**
shows the parent-page chain with links for ancestors. The block chooser groups
writing, media, and structure. Use Up or Down to select a result and Enter
to insert it. Markdown exports render
the link title as a wiki link and include the notebook name for breadcrumbs.

Formulas now support `lets`, `findIndex`, `flat`, `slice`, `substring`,
`test`, `match`, `repeat`, `median`, date ranges, and calendar month and year
adjustments, ISO weeks, quarter arithmetic, day-of-month extraction, row IDs,
and regex-based `replace` and `replaceAll`, in addition to existing expressions. Date and timestamp formulas also support UTC timestamps, clock units, and date formatting. Regex functions use Rust regex syntax. Some Notion functions,
property types, and block types still need compatibility work.


## Map and Dataview support

A Base with `type: map` uses an offline world map. The `coordinates` property
can point to a note property or a formula producing latitude and longitude.
Click a pin to open its note. The included Natural Earth map works without
tile servers and shows a low-resolution world overview.

Common fenced Dataview `TABLE` and `LIST` queries run in Reading mode. They
support boolean `FROM` expressions (`#tag`, quoted folders, `[[links]]`, `AND`,
`OR`, `NOT`, parentheses), `FLATTEN` aliases, filters, sorting, grouping,
limits, and calculated columns.

For custom offline raster tiles, put an XYZ pyramid inside the vault and use
a vault-relative template in a map view. A second template can supply the dark
theme tiles. Leave both out to use the bundled Natural Earth overview.

```yaml
views:
  - type: map
    coordinates: location
    mapTiles: atlas/{z}/{x}/{y}.png
    mapTilesDark: atlas-dark/{z}/{x}/{y}.png
```

In Reading mode, click **Run DataviewJS** on a fenced `dataviewjs` query.
The host supports pages, page paths, the current note, YAML properties, one tag
or folder source, common array transformations, and table, list, and text output.
Access tasks through `dv.pages().file.tasks` and display them with `dv.taskList`.
Async `dv.io.load` and `dv.io.csv` read local Markdown and CSV files inside the
mounted folder. Relative names resolve from the active note, and `dv.io.normalize`
returns a vault-relative path.

```dataviewjs
dv.table(["Title", "Status"],
  dv.pages("#school").sort(p => p.file.name)
    .map(p => [p.file.name, p.status]));
```

In a mounted vault, **Run local plugin…** accepts a CommonJS entry such as the
`main.js` from an Obsidian plugin folder. Leave the command ID blank to list
registered commands. Enter a listed ID to run a compatible callback.
Editor commands that use the supported text methods can propose changes to
the active Markdown note. Review **Proposed Markdown** and click **Apply to
draft** to edit the buffer. Save the draft to update the original file.

For standalone Bases with a custom view type, **Choose Bases layout plugin…**
runs a layout registered under that type. Use the third render argument to
draw native buttons and receive their action IDs when the layout reruns.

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

QuickJS loads a bounded snapshot and resolves local promises. The host
supports the methods documented here. Obsidian desktop and DOM APIs, Node
modules, full editor state, persistent plugin views, and other Dataview APIs
still require compatibility work.

Image and file blocks store selected files inside the NoteSys notebook.
Image blocks show a preview, and either block can export a copy of the
original bytes. Plain Markdown exports include attachment names. Video blocks
play local MP4, MOV, WebM, MKV, or AVI video inline with FFmpeg on PATH or
beside the NoteSys executable. Playback currently displays the video track.

## Productivity Suite

Open **Knowledge → Skykeep** and choose an installed Skykeep 0.1.46
executable, snapshot folder, or local SQLite `library.db` to read and manage
local notes (including rich-note body edits that rebase JSON formatting runs),
reminders, calendar events, and contacts, with guarded local creation and deletion.
The dashboard leads into the collection with a detail pane for the selected
record. Drive and Photos browse folders you select and preview local images
inline. Skykeep manages its own account and sync. The Productivity section
also opens this dashboard.

Open **Studio** in the Library for one workspace with WordCraft, GridCraft,
DeckCraft, FigCraft, and DesignCraft. The editor tabs keep open documents in
their existing sessions while you work elsewhere in NoteSys. **Close editor**
sends the editor its normal close request, including any save confirmation.
The editor stays closed until reopened. Open Studio editors can be closed
before exiting NoteSys.

The Windows Studio build starts its bundled editors in a hidden viewport and
docks each editor into the NoteSys work area. Those editors read the NoteSys
accent for selection and interaction colors. Document colors and templates
keep their own palettes. **Tools** contains PDF, Pinboard, Focus Writer, Media
& Web, and the lightweight Quick Document, Quick Sheet, and Quick Slides views.

Use `build_installer.ps1 -BuildStudio -RuntimeDir <path>` to rebuild both the
host and the embedded editors. The script writes the Windows installer ZIP
to `dist`. A Windows desktop test should open each editor, switch between two
unsaved drafts, resize the NoteSys window, change its accent, and close an
unsaved editor through its save prompt. Repeat resizing on a second monitor
with a different display scale if one is available.

## Offline workflow additions

- Mounted vault search indexes Markdown text and supports quoted phrases, OR,
  exclusion, and file, path, content, tag, line, and section terms. File previews,
  saved searches and heading bookmarks are in the same vault workspace.
- The property browser lists YAML fields and how many notes use them. Bases table
  cells can edit simple YAML properties. Drag a Kanban card to an existing
  column to update its grouped property. Complex or multi-line YAML still uses
  the Markdown editor. **Rename…** and **Set value…** update all notes that
  have the selected key. Renames check for key collisions. Bulk value changes
  accept YAML scalars and reject structured fields. Map markers use supported
  colors and glyphs.
- Databases can make templates from rows, link parent items and dependencies,
  and add nested filters. A configurable table-row button can toggle a checkbox
  or create a row from a template.
- Audio blocks play WAV attachments. PDF blocks preview the first page. Formula
  cells render supported link and style values, and `formatNumber` supports a
  subset of common number and currency formats.
- Retouche's design audit criteria were used during the UI review. Its overlay
  targets React. The Rust Glass droplet geometry is adapted in the egui slider
  and switch painter, with upstream notices in `docs/licenses/rust-glass`.

The Knowledge plugin dialogs follow Impeccable's guidance on hierarchy,
clear loading feedback, and constrained result panels.
Rust Glass geometry continues to apply only to the slider and switch painter.

Full offline compatibility with the Notion block and formula catalog remains open.


## Vault workspace

Choose **Knowledge → Markdown vault** for the folder tree, note tabs,
accent-colored tags and links, and note statistics. **Note details** shows
outgoing links, backlinks, and tags. Toggle **Graph** to see
the link graph beside the active note when the window is wide enough.
**Pages & databases** includes a searchable block picker.

Vault search normalizes titles, paths, tags, and aliases when indexing.
The search view reuses matching paths until the filter or index changes.
In an optimized Linux microbenchmark using 18,000 synthetic notes,
11,880,000 matches took a median of 0.63 seconds, down from 1.41 seconds
across three runs on the same machine. This measures query matching only.


The Utilities catalogue has its own file picker and 22 offline tools, including
YAML/CSV/XML conversion, URL inspection, Markdown-to-HTML rendering, CRC32/Gzip,
Image Converter (PNG/JPEG/TIFF with resize, rotation, flip, grayscale, and JPEG
quality), and PDF Preflight (page size, fonts, images, annotations, AcroForm,
encryption, and document metadata).
