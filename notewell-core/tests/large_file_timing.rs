//! Wall-clock checks that large files stay workable in the real editor (ignored by default,
//! since they time rather than assert). The counted regression tests for the same paths live
//! in agg-gui's `text_area` tests; the widget-level split of a keystroke is agg-gui's
//! `text_area_large_file_timing.rs`.
//!
//! - [`a_large_file_opens_and_types_quickly`]: a generated 100k-line `.rs` opened through the
//!   headless harness (`common/mod.rs`), timed to its first frame, per keystroke and frame at
//!   the top and at the end of the file, and across the rebuild a zoom step makes.
//!   `NOTEWELL_BENCH_LINES=n` changes the size.
//! - [`large_file_report`]: files of megabytes written to disk and opened through a
//!   disk-backed [`Platform`] as the native shell opens them, each with word wrap on and off:
//!   open (read, decode, document) to the first frame, keystroke and frame at the top, the
//!   middle and the end (split into the key event, the document's dirty check, the status
//!   bar's line and column, layout and paint), PageDown from the top, Ctrl+End, a page of
//!   scrolling up, select all and copy, Find (first match), the query typed into the find bar
//!   a key at a time (find as you type, each key with its frame), Find Next, Find Previous,
//!   a single Replace, Replace All, a
//!   save after one keystroke right after opening and a save after Replace All, and the
//!   process's working set and peak after opening, after that first save and after 50
//!   keystrokes (the peak after opening is the open's peak; the peak after the first save is
//!   above it only when the save needs more). The cases are `kind:megabytes` in
//!   `NOTEWELL_BENCH_CASES` (default `code:10,json:10,code:100,log:100`): `code` is Rust-like
//!   source of about 60-byte lines, `json` a few minified lines of 2 MB each, `log` a server
//!   log. `NOTEWELL_BENCH_WRAP=on|off` runs one wrap mode only; `NOTEWELL_BENCH_DIR` is where
//!   the files go (the system temp folder by default; each file is deleted after its case).
//!   The peak working set covers the whole process, so run one case per process to read it.
//!   Unwrapped, a `json` file's 2 MB lines paint only the part in view (agg-gui's
//!   `long_row.rs`), so that case takes seconds too; the 100 MB cases take longest.
//!
//! `cargo test -p notewell-core --release --test large_file_timing -- --ignored --nocapture`

mod common;

use std::cell::Cell;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use agg_gui::{App, Framebuffer, GfxCtx, Key, Modifiers, ThemePreference};
use common::{command, Harness, DESKTOP};
use notewell_core::samples::demo_platform;
use notewell_core::{
    build_app, install_theme_and_fonts, AppState, DirEntry, FileStamp, LineEnding, Platform,
    Workspace,
};

/// `lines` lines of Rust-like code, with a block comment now and then.
fn document(lines: usize) -> String {
    let mut s = String::with_capacity(lines * 48);
    for i in 0..lines {
        match i % 37 {
            0 => s.push_str("/* a block comment that\n"),
            1 => s.push_str("   ends on the next line */\n"),
            _ => s.push_str(&format!(
                "    let value_{i} = compute(\"text {i}\", {i}) + other_{i}; // note\n"
            )),
        }
    }
    s
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn key(h: &mut Harness, k: Key, mods: Modifiers) {
    h.app.on_key_down(k.clone(), mods);
    h.app.on_key_up(k, mods);
}

#[test]
#[ignore]
fn a_large_file_opens_and_types_quickly() {
    let lines: usize = std::env::var("NOTEWELL_BENCH_LINES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let path = "/bench/large.rs";
    let platform = demo_platform().with_file(path, document(lines));
    let mut h = Harness::with_workspace(DESKTOP, platform, Some(Workspace::new()));

    let t = Instant::now();
    h.state.open_paths(&[path.into()]);
    h.frame();
    let open = ms(t);
    h.settle();

    let reps = 20;
    // The whole app's frame with nothing changed: the harness's paint and
    // pixel copy at 1280 × 800, the floor under every other number.
    let t = Instant::now();
    for _ in 0..reps {
        h.frame();
    }
    let idle = ms(t) / reps as f64;
    let t = Instant::now();
    for _ in 0..reps {
        key(&mut h, Key::Char('x'), Modifiers::default());
        h.frame();
    }
    let key_top = ms(t) / reps as f64;

    key(&mut h, Key::End, command(false));
    h.settle();
    let t = Instant::now();
    for _ in 0..reps {
        key(&mut h, Key::Char('x'), Modifiers::default());
        h.frame();
    }
    let key_end = ms(t) / reps as f64;

    let t = Instant::now();
    h.command_key(Key::Char('='), false);
    h.frame();
    let rebuild = ms(t);

    eprintln!(
        "{lines} lines: open + first frame {open:.0} ms, idle frame {idle:.1} ms, key + frame {key_top:.1} ms (top), \
         {key_end:.1} ms (end), zoom rebuild at the end + frame {rebuild:.1} ms"
    );
}

// ---- megabyte files on disk -------------------------------------------------------------

/// The platform the report opens and saves through: the disk, as `notewell-native`'s, with the
/// time of the last whole-file read kept for the open breakdown. Dialogs and the session are
/// inert.
#[derive(Default)]
struct DiskPlatform {
    last_read: Cell<Duration>,
}

impl Platform for DiskPlatform {
    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        let t = Instant::now();
        let bytes = std::fs::read(path);
        self.last_read.set(t.elapsed());
        bytes
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        // A temporary file beside the target renamed over it, as the native shell writes.
        let tmp = path.with_extension("notewell-tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)
    }

    fn read_file_with_capacity(
        &self,
        path: &Path,
        capacity: &dyn Fn(usize) -> usize,
    ) -> io::Result<Vec<u8>> {
        // Into a buffer with the editor's room, as the native shell reads.
        let t = Instant::now();
        let mut file = std::fs::File::open(path)?;
        let len = file.metadata()?.len() as usize;
        let mut bytes = Vec::with_capacity(capacity(len).max(len));
        io::Read::read_to_end(&mut file, &mut bytes)?;
        self.last_read.set(t.elapsed());
        Ok(bytes)
    }

    fn write_file_with(
        &self,
        path: &Path,
        write: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        // Streamed into the temporary file, as the native shell saves.
        let tmp = path.with_extension("notewell-tmp");
        let mut file = std::fs::File::create(&tmp)?;
        write(&mut file)?;
        file.flush()?;
        drop(file);
        std::fs::rename(&tmp, path)
    }

    fn file_stamp(&self, path: &Path) -> Option<FileStamp> {
        let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        let modified = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        Some(FileStamp {
            len: meta.len(),
            modified: modified.as_nanos(),
        })
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is not listed", path.display()),
        ))
    }

    fn pick_open_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }

    fn pick_save_path(&self, _: &str, _: Option<&Path>) -> Option<PathBuf> {
        None
    }

    fn load_session(&self) -> Option<String> {
        None
    }

    fn save_session(&self, _: &str) {}
}

/// Write a generated file of `kind` of at least `megabytes` MB to `path`, a line at a time.
fn write_file(path: &Path, kind: &str, megabytes: usize) -> io::Result<()> {
    let target = megabytes * 1024 * 1024;
    let mut out = BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
    let mut written = 0;
    let mut i = 0usize;
    while written < target {
        let line = match kind {
            "json" => json_line(i, 2 * 1024 * 1024),
            "log" => log_line(i),
            _ => code_line(i),
        };
        out.write_all(line.as_bytes())?;
        written += line.len();
        i += 1;
    }
    out.flush()
}

/// One line of Rust-like source, about 60 bytes on average, with a block comment now and then.
fn code_line(i: usize) -> String {
    let indent = "    ".repeat(i % 3);
    match i % 37 {
        0 => format!("{indent}/* a block comment that\n"),
        1 => format!("{indent}   ends on the next line */\n"),
        5 | 17 | 29 => "\n".to_owned(),
        11 => format!("{indent}fn function_{i}(alpha: u32, beta: &str) -> usize {{\n"),
        13 => format!("{indent}}}\n"),
        _ => format!("{indent}let value_{i} = compute(alpha, {i}); // note\n"),
    }
}

/// One line of minified JSON of about `bytes` bytes: an array of small records.
fn json_line(i: usize, bytes: usize) -> String {
    let mut s = String::with_capacity(bytes + 200);
    s.push('[');
    let mut n = 0;
    while s.len() < bytes {
        if n > 0 {
            s.push(',');
        }
        let id = i * 100_000 + n;
        s.push_str(&format!(
            "{{\"id\":{id},\"name\":\"item {id}\",\"tags\":[\"a\",\"b{}\"],\"value\":{}.5,\
             \"nested\":{{\"x\":{},\"y\":true}}}}",
            n % 7,
            n % 1000,
            n % 13
        ));
        n += 1;
    }
    s.push_str("]\n");
    s
}

/// One line of a web server's log, about 100 bytes, an `ERROR` every 50th line.
fn log_line(i: usize) -> String {
    let level = if i.is_multiple_of(50) {
        "ERROR"
    } else {
        "INFO "
    };
    let (h, m, s, frac) = (i / 3_600_000 % 24, i / 60_000 % 60, i / 1000 % 60, i % 1000);
    format!(
        "2026-12-10 {h:02}:{m:02}:{s:02}.{frac:03} {level} [worker-{:02}] GET /api/items/{} 200 {}ms \
         req={:08x}\n",
        i % 16,
        i * 7 % 100_000,
        i % 97,
        i.wrapping_mul(2_654_435_761) & 0xffff_ffff
    )
}

/// The query Find and Replace All look for in a file of `kind`.
fn query_for(kind: &str) -> &'static str {
    match kind {
        "json" => "nested",
        "log" => "ERROR",
        _ => "compute",
    }
}

/// The process's working set and peak working set in MB, as the OS reports them.
fn working_set_mb() -> Option<(f64, f64)> {
    let mb = |bytes: f64| bytes / (1024.0 * 1024.0);
    if cfg!(windows) {
        let script = format!(
            "$p = Get-Process -Id {}; \"$($p.WorkingSet64) $($p.PeakWorkingSet64)\"",
            std::process::id()
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output()
            .ok()?;
        let text = String::from_utf8(out.stdout).ok()?;
        let mut parts = text.split_whitespace().map(|v| v.parse::<f64>().ok());
        Some((mb(parts.next()??), mb(parts.next()??)))
    } else {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let field = |name: &str| {
            status
                .lines()
                .find(|l| l.starts_with(name))?
                .split_whitespace()
                .nth(1)?
                .parse::<f64>()
                .ok()
        };
        Some((mb(field("VmRSS:")? * 1024.0), mb(field("VmHWM:")? * 1024.0)))
    }
}

/// The app on a disk platform, laid out and painted into one reused framebuffer.
struct Bench {
    state: AppState,
    app: App,
    platform: Rc<DiskPlatform>,
    fb: Framebuffer,
}

/// Layout and paint time of one frame.
#[derive(Default, Clone, Copy)]
struct FrameTime {
    layout: Duration,
    paint: Duration,
}

impl Bench {
    fn new(wrap: bool) -> Bench {
        agg_gui::ui_thread::mark_current_thread_as_ui_thread_with_own_queue();
        let fonts = install_theme_and_fonts(1.0).expect("bundled fonts load");
        let platform = Rc::new(DiskPlatform::default());
        let mut workspace = Workspace::new();
        workspace.set_word_wrap(wrap);
        let state = AppState::with_theme_detector(
            workspace,
            Rc::clone(&platform) as Rc<dyn Platform>,
            fonts,
            Rc::new(|| ThemePreference::Dark),
        );
        let app = build_app(state.clone());
        let fb = Framebuffer::new(DESKTOP.width as u32, DESKTOP.height as u32);
        let mut bench = Bench {
            state,
            app,
            platform,
            fb,
        };
        for _ in 0..3 {
            bench.frame();
        }
        bench
    }

    fn frame(&mut self) -> FrameTime {
        let t = Instant::now();
        self.app.layout(DESKTOP);
        let layout = t.elapsed();
        let t = Instant::now();
        {
            let mut ctx = GfxCtx::new(&mut self.fb);
            self.app.paint(&mut ctx);
        }
        FrameTime {
            layout,
            paint: t.elapsed(),
        }
    }

    fn key(&mut self, k: Key, mods: Modifiers) {
        self.app.on_key_down(k.clone(), mods);
        self.app.on_key_up(k, mods);
    }

    /// `f` on the active document.
    fn doc<R>(&self, f: impl FnOnce(&notewell_core::Document) -> R) -> R {
        let ws = self.state.workspace().borrow();
        f(ws.active_document().expect("a document is open"))
    }

    /// Put the caret at the start of the line holding byte `at`.
    fn caret_to_line_of(&mut self, at: usize) {
        self.doc(|d| {
            let edit = d.edit_state();
            let mut st = edit.borrow_mut();
            let mut at = at.min(st.text.len());
            while !st.text.is_char_boundary(at) {
                at -= 1;
            }
            let start = st.text[..at].rfind('\n').map_or(0, |p| p + 1);
            st.cursor = start;
            st.anchor = start;
        });
        self.frame();
        self.frame();
    }

    /// Type `reps` characters, each followed by a frame, split into its parts.
    fn type_split(&mut self, reps: usize) -> KeySplit {
        let mut split = KeySplit::default();
        for i in 0..reps {
            let c = if i % 5 == 4 { ' ' } else { 'x' };
            let t = Instant::now();
            self.key(Key::Char(c), Modifiers::default());
            split.event += t.elapsed();
            // The frame asks these of the document; asked here first, the frame's own calls
            // hit the dirty check's cache, and the line and column cost is counted twice
            // (it is not cached), so the frame's share of it is subtracted below.
            let t = Instant::now();
            self.doc(|d| d.is_dirty());
            split.dirty += t.elapsed();
            let t = Instant::now();
            self.doc(|d| d.cursor_line_col());
            let line_col = t.elapsed();
            split.line_col += line_col;
            let f = self.frame();
            split.layout += f.layout.saturating_sub(line_col);
            split.paint += f.paint;
        }
        split.reps = reps;
        split
    }
}

/// A keystroke and its frame, summed over `reps` keystrokes.
#[derive(Default)]
struct KeySplit {
    reps: usize,
    event: Duration,
    dirty: Duration,
    line_col: Duration,
    layout: Duration,
    paint: Duration,
}

impl KeySplit {
    fn total_ms(&self) -> f64 {
        let sum = self.event + self.dirty + self.line_col + self.layout + self.paint;
        d_ms(sum) / self.reps.max(1) as f64
    }

    fn describe(&self) -> String {
        let n = self.reps.max(1) as f64;
        format!(
            "{:.1} ms [event {:.1}, dirty {:.1}, line/col {:.1}, layout {:.1}, paint {:.1}]",
            self.total_ms(),
            d_ms(self.event) / n,
            d_ms(self.dirty) / n,
            d_ms(self.line_col) / n,
            d_ms(self.layout) / n,
            d_ms(self.paint) / n
        )
    }
}

fn d_ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Time `f` and one frame after it, in ms.
fn timed(bench: &mut Bench, f: impl FnOnce(&mut Bench)) -> f64 {
    let t = Instant::now();
    f(bench);
    bench.frame();
    ms(t)
}

fn memory_text() -> String {
    working_set_mb().map_or_else(
        || "n/a".to_owned(),
        |(ws, peak)| format!("{ws:.0} MB (peak {peak:.0} MB)"),
    )
}

fn report_case(dir: &Path, kind: &str, megabytes: usize, wrap: bool) {
    let ext = match kind {
        "json" => "json",
        "log" => "log",
        _ => "rs",
    };
    let path = dir.join(format!("notewell-bench-{kind}-{megabytes}mb.{ext}"));
    write_file(&path, kind, megabytes).expect("writes the bench file");
    let file_len = std::fs::metadata(&path).map_or(0, |m| m.len());
    let mut b = Bench::new(wrap);
    let mem_before = memory_text();

    // Open: the read, decode and document (all inside `open_paths`), then the first frame.
    let t = Instant::now();
    b.state.open_paths(std::slice::from_ref(&path));
    let open_doc = t.elapsed();
    let first = b.frame();
    let open_total = ms(t);
    let read = b.platform.last_read.get();
    let second = timed(&mut b, |_| {});
    let mem_open = memory_text();
    // A frame with nothing changed: the floor under every number below.
    let idle = (0..5).map(|_| timed(&mut b, |_| {})).sum::<f64>() / 5.0;
    let (len, lines) = b.doc(|d| {
        let st = d.edit_state();
        let st = st.borrow();
        (st.text.len(), st.text.matches('\n').count() + 1)
    });

    // A save after one keystroke, before typing and finding grow the process: its time, and
    // the process's peak after it, which is above the peak at open only when the save needs
    // more memory than the open did.
    b.key(Key::Char('x'), Modifiers::default());
    b.frame();
    let save_one = timed(&mut b, |b| b.state.save_active());
    let saved_one = b.doc(|d| !d.is_dirty());
    let mem_save = memory_text();

    // A slow file types fewer keys, so a case still ends in minutes.
    let probe = b.type_split(1);
    let reps = if probe.total_ms() > 400.0 { 2 } else { 5 };
    let top = b.type_split(reps);
    // Pages down from the top, into rows no frame has shown yet.
    let page_down = (0..reps)
        .map(|_| timed(&mut b, |b| b.key(Key::PageDown, Modifiers::default())))
        .sum::<f64>()
        / reps as f64;
    b.caret_to_line_of(len / 2);
    let mid = b.type_split(reps);
    let ctrl_end = timed(&mut b, |b| b.key(Key::End, command(false)));
    b.frame();
    let end = b.type_split(reps);
    let page = (0..reps)
        .map(|_| timed(&mut b, |b| b.key(Key::PageUp, Modifiers::default())))
        .sum::<f64>()
        / reps as f64;
    let wheel = {
        let (x, y) = (DESKTOP.width * 0.6, DESKTOP.height * 0.5);
        b.app.on_mouse_move(x, y);
        (0..reps)
            .map(|_| timed(&mut b, |b| b.app.on_mouse_wheel_xy(x, y, 0.0, 3.0)))
            .sum::<f64>()
            / reps as f64
    };
    let typed_before = 1 + 3 * reps;
    let fifty = 50usize.saturating_sub(typed_before);
    let t = Instant::now();
    b.type_split(fifty);
    let fifty_ms = ms(t);
    let mem_typed = memory_text();

    let select_all = timed(&mut b, |b| b.key(Key::Char('a'), command(false)));
    let copy = timed(&mut b, |b| b.key(Key::Char('c'), command(false)));
    b.caret_to_line_of(0);

    let query = query_for(kind);
    b.state.open_find(true);
    b.frame();
    let find_first = timed(&mut b, |b| {
        *b.state.find_query_cell().borrow_mut() = query.to_owned();
        b.state.find_query_changed();
    });
    // Find as you type: the query emptied, then typed into the bar's field a character at a
    // time, each key with its frame (the bar's status is part of the frame).
    b.caret_to_line_of(0);
    b.state.find_query_cell().borrow_mut().clear();
    b.state.find_query_changed();
    b.frame();
    b.frame();
    let typed: Vec<f64> = query
        .chars()
        .map(|c| timed(&mut b, |b| b.key(Key::Char(c), Modifiers::default())))
        .collect();
    assert_eq!(
        *b.state.find_query_cell().borrow(),
        query,
        "the keys reach the find bar"
    );
    let typed_avg = typed.iter().sum::<f64>() / typed.len().max(1) as f64;
    let typed_max = typed.iter().cloned().fold(0.0, f64::max);
    let typed_text = typed
        .iter()
        .map(|t| format!("{t:.0}"))
        .collect::<Vec<_>>()
        .join(", ");
    // Find Next, each with its frame.
    let find_next = (0..reps)
        .map(|_| timed(&mut b, |b| b.state.find_next()))
        .sum::<f64>()
        / reps as f64;
    // The bar's status once its count of the matches has settled ("i of n", counted a piece
    // per frame), and the frames and time that took.
    let t = Instant::now();
    let mut settle_frames = 0;
    while b.state.find_status().0.ends_with('+') && settle_frames < 10_000 {
        b.frame();
        settle_frames += 1;
    }
    let settle = ms(t);
    let status = b.state.find_status().0;
    // Find Previous, each with its frame, from the match Find Next left selected.
    let find_prev = (0..reps)
        .map(|_| timed(&mut b, |b| b.state.find_prev()))
        .sum::<f64>()
        / reps as f64;
    // A single Replace of the selected match (then the next match selected), each with its
    // frame, the replacement set beforehand.
    *b.state.find_replacement_cell().borrow_mut() = format!("{query}2");
    let replace_one = (0..reps)
        .map(|_| timed(&mut b, |b| b.state.replace_current()))
        .sum::<f64>()
        / reps as f64;
    let replace_all = timed(&mut b, |b| {
        *b.state.find_replacement_cell().borrow_mut() = format!("{query}2");
        b.state.replace_all();
    });
    b.state.close_find();
    b.frame();
    let save = timed(&mut b, |b| b.state.save_active());
    let saved = b.doc(|d| !d.is_dirty());

    // The decode on its own, after the memory readings so its copies do not count there.
    let bytes = DiskPlatform::default()
        .read_file_with_capacity(&path, &agg_gui::text_buffer_capacity)
        .expect("reads the bench file back");
    let t = Instant::now();
    let decoded = notewell_core::encoding::load(bytes, LineEnding::Lf);
    let decode = ms(t);
    drop(decoded);
    drop(b);
    let _ = std::fs::remove_file(&path);

    println!(
        "{kind} {megabytes} MB ({file_len} bytes, {lines} lines, {len} bytes of text) wrap {wrap}\n\
         \x20 open to first frame {open_total:.0} ms [read {:.0}, decode {decode:.0} (alone), \
         open_paths total {:.0}, first layout {:.0}, first paint {:.0}], next frame {second:.1} ms, idle frame {idle:.1} ms\n\
         \x20 memory: before {mem_before}, after open {mem_open}, after 50 keys {mem_typed}\n\
         \x20 save after one key {save_one:.1} ms (clean after: {saved_one}), memory after it {mem_save}\n\
         \x20 key top {}\n  key mid {}\n  key end {}\n\
         \x20 PageDown from the top {page_down:.1} ms, Ctrl+End {ctrl_end:.1} ms, PageUp {page:.1} ms, wheel 3 notches {wheel:.1} ms, \
         {fifty} more keys {fifty_ms:.0} ms\n\
         \x20 select all {select_all:.1} ms, copy {copy:.1} ms\n\
         \x20 find '{query}' first match {find_first:.1} ms, typed a key at a time {typed_avg:.1} ms \
         avg, {typed_max:.1} max [{typed_text}], Find Next {find_next:.1} ms, status '{status}' \
         (settled in {settle_frames} frames, {settle:.0} ms), Find Previous {find_prev:.1} ms\n\
         \x20 replace one {replace_one:.1} ms, replace all {replace_all:.1} ms, save {save:.1} ms (clean after: {saved})",
        d_ms(read),
        d_ms(open_doc),
        d_ms(first.layout),
        d_ms(first.paint),
        top.describe(),
        mid.describe(),
        end.describe(),
    );
}

#[test]
#[ignore = "timing report; run in release with --ignored --nocapture"]
fn large_file_report() {
    let dir = std::env::var_os("NOTEWELL_BENCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let cases = std::env::var("NOTEWELL_BENCH_CASES")
        .unwrap_or_else(|_| "code:10,json:10,code:100,log:100".to_owned());
    let wraps: Vec<bool> = match std::env::var("NOTEWELL_BENCH_WRAP").as_deref() {
        Ok("on") => vec![true],
        Ok("off") => vec![false],
        _ => vec![true, false],
    };
    for case in cases.split(',') {
        let (kind, mb) = case.split_once(':').unwrap_or((case, "10"));
        let mb: usize = mb.trim().parse().unwrap_or(10);
        for &wrap in &wraps {
            report_case(&dir, kind.trim(), mb, wrap);
        }
    }
}
