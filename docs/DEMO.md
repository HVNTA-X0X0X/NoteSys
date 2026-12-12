# Recording NoteSys: the demo mode

NoteSys can play a short story against its own **real** screens and record it, for a website, a store
page or the docs. Nothing is faked: the toolbar really switches tools, the ink really lands in the
notebook, the note really autosaves into a folder. A drawn cursor and a click ripple are laid over it.

```bash
cargo build --release
tools/make_demo.sh tools     # pen -> highlighter -> eraser on lecture notes
tools/make_demo.sh cloud     # draw a line; the note is saved into the OneDrive folder; status says so
tools/make_demo.sh splash    # the launch morph (see-through window composited onto a backdrop)
```

Each run writes to `demo-<story>/`: `<story>.mp4`, `<story>.gif`, `poster.png` (the one frame that tells the
story alone), the numbered frames, `frames.txt` (the timing list) and `report.txt`.

Options (environment): `DEMO_THEME=light|dark`, `DEMO_SIZE=1280x800`, `DEMO_SCALE=2` (film at a 2x display: sharper,
slower), `NOTESYS_BIN=<program>`. Needs `xvfb-run` and `ffmpeg`.

## How it works

* `src/demo/mod.rs`: a story is a list of beats (`Act`): move the cursor to a named control, click, pick a tool,
  draw along a path, erase, type, answer, jump to a page, mark the poster, set the crop. Controls register their
  names with `demo::target` (every icon button does, by its tooltip).
* Each frame is captured with egui's screenshot command, cropped to the story's frame and saved with its time;
  ffmpeg turns the list into a video that plays at real speed even when capture is slower than 30 fps.
* **Rules in code**: every story must end, have a poster beat and a crop, and run 5 to 20 seconds (unit test).
  `src/demo/lint.rs` checks the live frames: a control sticking out of its bar, two controls overlapping, or a
  control more than a point off the row's centre line. Any of those fails the recording (exit status 3, listed in
  `report.txt`). The same checks run in the unit tests on every tool's bar, in light and dark.

## What is scripted, honestly

* The cloud story points the OneDrive desktop-app route at a temporary folder, so the sync is real but the
  "OneDrive" is a directory.
* The cursor is drawn, not the real pointer, so the pen/eraser follow the script rather than input events.
* The splash needs a compositor to be see-through; the recording composites it onto a backdrop.
* Capture runs at whatever the machine manages (about 11 frames/s in a software-rendered debug build).
