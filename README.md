# Notewell

*Nota bene* for your files: a fast, tabbed notepad for reading and editing code and Markdown,
with a folder sidebar so the rest of the folder is one click away. Written in Rust on
[agg-gui](https://github.com/larsbrubaker/agg-gui); runs natively on Windows, macOS and Linux,
and in the browser.

[![Notewell](readme_hero.png)](https://larsbrubaker.github.io/Notewell/)

[**Try it in your browser**](https://larsbrubaker.github.io/Notewell/) — the demo opens
Notewell's own source code.

## Features

- **Tabs** — open many files at once; an unsaved file shows a dot. Single-click in the sidebar
  opens a preview tab that the next click replaces; edit it or double-click to keep it. Drag a
  tab to move it. Each tab keeps its own undo history and scroll position when you switch away
  and back.
- **Code** — syntax colouring chosen by file extension (block comments, multi-line strings and
  Markdown code fences coloured on every line they span), line numbers, word wrap.
- **Markdown, natively** — a rendered view you can type in, the source, or both side by side.
- **Pictures** — PNG, JPEG, GIF, WebP, BMP and ICO files open in an image viewer, told apart
  by their content rather than their name: fitted to the tab, zoomed with the mouse wheel around
  the pointer (or `+` / `-`, `1` for 100% and `0` to fit), dragged to pan, sharp pixels when
  zoomed in and a checkerboard behind transparency. Pictures are only shown, never written. An
  SVG opens rendered, with a Source view of its text you can edit.
- **3D models** — open an STL, OBJ, OFF or PLY mesh in a read-only tab. Try
  `assets/samples/crystal.obj` in the demo. Drag to orbit, middle-drag to pan and scroll
  to zoom. Command/Ctrl-drag or right-drag rotates from any tool. Add Shift to pan
  or Option/Alt to zoom. Release to restore the selected tool. Click a face, edge or corner of the cube to align the view. The buttons
  around it include rotate, pan and zoom modes. **Nav** or **N** toggles the overlay.
  **Fit** resets the camera. **X-ray** shows internal surfaces. **Peel** sorts
  transparent layers by depth. Each tab keeps its view while you switch files.
  Geometry previews omit textures and materials. PLY support covers ASCII and
  little-endian files with float XYZ and triangle or polygon faces.
- **Drop files** on the window to open them (in the browser too, where Open shows the
  browser's file picker).
- **Folder sidebar** — the folder you are working in, as a tree (Ctrl+B to hide).
  Right-click a file or folder to copy its path or name, show it in your file manager or open
  it in its default app.
- **Search in files** — type in the field above the tree to find text in every file of the
  folder, with match case, whole word and regular expressions. Click a match to open its file
  there. Unsaved edits are searched too; files `.gitignore` lists are skipped unless you turn
  them on. Right-click a folder and pick "Find in Folder..." to search only there.
- **Your files stay yours** — encoding (UTF-8, UTF-8 with BOM, UTF-16) and line endings
  (LF, CRLF, CR) are kept on save and shown in the status bar; a file that is not valid text
  opens read-only, and saves replace the file only once the new copy is fully written.
- **Languages** — Rust, C, C++, C#, Java, JavaScript, TypeScript, Python, Go, TOML, JSON,
  YAML, shell, PowerShell, HTML, XML, CSS, SQL and Markdown.
- **Light and dark** — follows your system's light or dark setting (the browser's in the web
  demo) and switches when you change it; the theme button in the toolbar pins Light or Dark
  instead, and remembers your choice.
- **Changed on disk** — a file another program changes reloads by itself (the caret stays
  put); if you have unsaved edits, a banner asks whether to reload or keep yours, and saving
  over someone else's change asks first. A deleted file's tab is struck through, and saving
  brings the file back.
- **Recent files** — right-click (or long-press) the Open button for the last 15 files you
  opened; Ctrl+Shift+T reopens the tab you just closed.
- **Zoom** — Ctrl+= / Ctrl+- / Ctrl+0 or Ctrl+mouse wheel scale the document text from 50% to
  300% (the app around it stays put); the status bar shows the zoom, and a click on it resets.
- **Picks up where you left off** — open tabs, including unsaved text, come back next time,
  with the recent files and the zoom.

## Build and run

Notewell builds against agg-gui as a sibling checkout (see `CLAUDE.md`); the easiest way to get
everything is the [rust-apps](https://github.com/larsbrubaker/rust-apps) superproject:

```sh
git clone --recurse-submodules https://github.com/larsbrubaker/rust-apps.git
cd rust-apps/Notewell
cargo run --release -p notewell-native -- path/to/a/folder-or-file
```

On macOS you can double-click `run-mac.command` (or run `./run-mac.command [PATH...]`);
on Windows, double-click `run-windows.cmd` (or run `run-windows.cmd [PATH...]`).

### Measuring desktop startup

After building, run the executable directly to exclude Cargo's build checks. In PowerShell
from this folder, run

```powershell
$env:AGG_GUI_TRACE_STARTUP = '1'
.\target\release\notewell.exe
Remove-Item Env:AGG_GUI_TRACE_STARTUP
```

On macOS or Linux, run `AGG_GUI_TRACE_STARTUP=1 ./target/release/notewell`.
The shell prints the graphics backend and adapter, plus cumulative times from shell
initialization through window creation, GPU setup, app construction (including session
restore), renderer setup, window display and first frame presentation. The last two can
occur in either order when the OS allows drawing to a hidden window.

## Keyboard

| Keys | Action |
|---|---|
| Ctrl+N / Ctrl+O / Ctrl+Shift+O | New tab / open files / open folder |
| Ctrl+S / Ctrl+Shift+S / Ctrl+Alt+S | Save / save as / save all |
| Ctrl+W, middle-click a tab | Close tab |
| Ctrl+Shift+T | Reopen the last closed tab (desktop only; the browser keeps it) |
| Right-click / long-press the Open button | Recent files |
| Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+PageDown / Ctrl+PageUp | Next / previous tab (with two or more open; in the browser, clicking a tab always works, since browsers keep Ctrl+Tab and some keep Ctrl+PageUp / PageDown) |
| Ctrl+Shift+PageDown / Ctrl+Shift+PageUp | Move the tab right / left |
| F6 / Shift+F6 | Move the keyboard to the next / previous area (desktop; browsers use F6 for the address bar) |
| Ctrl+B | Show or hide the sidebar (outside the Markdown editor, where it is bold) |
| Ctrl+F | Find (the selection, if one line, becomes the query) |
| Ctrl+Shift+F | Search in the sidebar folder's files (the selection, if one line, becomes the query) |
| In the search field: Enter / Down / Esc | Search now / go to the results / clear, then back to the editor |
| In the search results: Up / Down, Enter, Left / Right, Esc | Show the previous / next match, go to it in the editor, collapse / expand a file, back to the field |
| Ctrl+H (Cmd+Option+F on macOS, where Cmd+H hides the app) | Find and replace |
| F3 / Shift+F3, Enter / Shift+Enter in the find bar | Next / previous match |
| Ctrl+G, click "Ln x, Col y" | Go to line (`line` or `line:column`) |
| Ctrl+= or Ctrl++, Ctrl+wheel forward | Zoom in |
| Ctrl+-, Ctrl+wheel back | Zoom out |
| Ctrl+0, click the zoom in the status bar | Zoom back to 100% |
| On a picture: wheel (with or without Ctrl), `+` / `-`, Ctrl+= / Ctrl+- | Zoom the picture around the pointer / the middle |
| On a picture: `0`, Ctrl+0, click the zoom in the status bar / `1` / double-click | Fit to the tab / 100% / switch between the two |
| On a picture: drag, arrow keys | Pan |

On macOS, Cmd takes the place of Ctrl, except in Ctrl+Tab / Ctrl+Shift+Tab: switching tabs
stays on Ctrl there, because macOS keeps Cmd+Tab for switching apps (Cmd+PageDown /
Cmd+PageUp switch tabs too).

## License

MIT. Cascadia Code is © Microsoft, under the SIL Open Font License 1.1
(`notewell-core/assets/fonts/CascadiaCode-LICENSE-OFL.txt`).
