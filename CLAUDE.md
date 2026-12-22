# Notewell — working charter

A tabbed notepad for reading and editing code and Markdown, with a folder sidebar: the everyday
feature set of Notepad++ and the Windows 11 Notepad, plus native Markdown (a WYSIWYG view you
can type in, the source, or both side by side). Built on agg-gui; runs natively on Windows,
macOS and Linux, and as WebAssembly on GitHub Pages (a demo over Notewell's own sources).

## The pillars

**All UI through agg-gui.** Every tab, button and line of text is painted by agg-gui. The
shells (`notewell-native`, `notewell-web`) only supply services through the core's `Platform`
trait (reading and writing files, listing folders, file dialogs, the saved session).

**Improve agg-gui, don't work around it.** agg-gui is a path dependency on the sibling
checkout. When Notewell needs something agg-gui lacks (a stateful highlighter, closable
document tabs, a rope buffer for huge files), add it there with its own tests, then use it.

**Never lose or rewrite a user's file.** A file opened and saved without edits comes back byte
for byte: its encoding, BOM and line endings are kept. Markdown opened in the rendered view is
not re-serialised unless the user edits it there. Closing an unsaved tab asks first.

**No stubs, test-first fixes.** Every function is complete. Reproduce a bug in a failing test,
fix it, keep the test. Never weaken or delete a test to make it pass.

**Icons are Font Awesome 4.7** by code point (`fonts::fa`). No image icons. The one exception
is the sidebar toggle: 4.7 has no panel icon, so it is a vector icon (a box with a left panel)
drawn by agg-gui as a stock icon, sized and coloured like the font glyphs (Lars, 2026-12-09).

## Layout

```
notewell-core/    rlib, everything testable (see src/lib.rs for the module map)
  assets/fonts/   Cascadia Code (OFL) for code; UI text is agg-gui's Noto Sans
  tests/          round-trip, highlighting and headless UI tests
                  (NOTEWELL_SNAPSHOT_DIR=dir writes PNGs of the window)
notewell-native/  bin: the agg-gui-shell window, std::fs, rfd file dialogs, command-line
                  paths, the session file in the user's config folder
notewell-web/     cdylib: the browser Platform (Notewell's own sources as the sample folder,
                  the session in localStorage)
web/              index.html + vite bootstrap
```

## Build, test, run

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p notewell-web --target wasm32-unknown-unknown -- -D warnings
cargo fmt --package notewell-core --package notewell-native --package notewell-web
cargo run -p notewell-native -- [files or a folder]
wasm-pack build notewell-web --target web --out-dir ../web/public/pkg --no-typescript --dev
cd web && bun install && bun run dev      # http://localhost:5173
```

The web demo's sample folder is Notewell's own sources, pulled in with `include_str!` by
`notewell-core/src/samples.rs`: moving or renaming a file listed there breaks the build, so
update its list along with it.

`NOTEWELL_SCREENSHOT=out.png cargo run -p notewell-native -- <paths>` paints a few frames,
writes the window to `out.png` and exits (the README hero image).
Run `scripts/pre-commit-check.ps1` (or `.sh`) before committing; it mirrors CI.

## agg-gui is a path dependency

`Cargo.toml` patches `agg-gui`, `agg-gui-shell` and `agg-gui-web-shell` to `../agg-gui/...`,
the layout of the rust-apps superproject. CI clones agg-gui, agg-rust and tess2-rust beside the
checkout the same way. A change Notewell needs in agg-gui lands in agg-gui first (its own
commit, tests and push), then Notewell uses it.

## Coding standards

- Files stay at or below 800 lines (`tests/file_line_count.rs`); split real modules. Never
  shorten a file by deleting comments or blank lines.
- Every file starts with a comment saying what it is for and how it relates to the rest.
- Documentation lives in the code (file headers and doc comments), in the present tense, saying
  why. Markdown only for `README.md`, `CLAUDE.md` and `.claude/`.
- No `unwrap()` outside tests; `expect` only for impossible states with a clear message.
- No `unsafe`.
- Never guess at performance: measure first, and keep a change only if the numbers move.

## Orchestration pattern

The main session acts as planner and orchestrator only: it does not write or edit code
directly. All implementation is delegated to the `implementer` subagent, one scoped step at a
time. All post-change review is delegated to the `reviewer` subagent. The main session handles
planning, architecture decisions, and synthesising subagent results.

## Disk space

Rust builds fill the drive fast, and every worktree builds its own `target/`. Before
dispatching an implementer, creating a worktree or starting a cold build, check free disk
(`Get-PSDrive C` on Windows, `df -h` elsewhere) and what is building (`Get-Process cargo,rustc`).
Under 50 GB free, `cargo clean` targets that no running build uses before going on. An
implementer that hits "No space left on device" stops and reports it; it does not retry.

## Branches and worktrees

When a task is complete, commit it, land it on `main` and push, then delete its branch and
remove its worktree, including any worktrees its sub-agents made. Only work still in progress
keeps a branch.

## Roadmap

Built in order; each step lands with tests.

1. Tabs, open/save with encoding and line-ending round-trips, code highlighting by extension,
   Markdown rendered/source/split, folder sidebar, status bar, session restore, the web demo.
2. Find and replace (case, whole word, regex), Go to line, file changed on disk (reload or ask),
   recent files, zoom.
3. agg-gui upgrades: a highlighter that carries state between lines (block comments, multi-line
   strings), closable reorderable document tabs as a stock widget (move `ui/doc_tabs.rs` there,
   with drag-reorder), undo history that lives with the shared `TextEditState` so switching
   tabs keeps it (and the scroll position), a read-only `TextArea` that still selects and
   copies, letting an app claim Ctrl+Tab before focus traversal, a large-file buffer (measure
   10 MB and 100 MB first).
4. Viewer tabs for files that are not text, read-only so the never-rewrite pillar holds:
   images first (PNG, JPEG, SVG; zoom to fit, pan), then 3D meshes (STL, OBJ, 3MF; an orbit
   view, reusing a 3D view from another rust-apps crate if one fits, and failing gracefully
   in the browser when WebGPU is missing).
5. A source viewer other rust-apps can embed: the core opens a read-only folder from a
   manifest, and each app's web demo gets a "View source" button. Deploy publishes the
   sources beside the app with a generated manifest and the viewer fetches a file only when
   it is opened, so the app's download does not grow (no hand-kept `include_str!` lists).
   Prove it on one or two apps (Critters, HDTreeMap) before rolling it out to the rest.
6. Later: multiple cursors, folding, minimap, compare two files, Markdown
   outline, command palette, export Markdown to HTML/PDF.
