//! # Notewell desktop shell
//!
//! The `notewell` binary. agg-gui-shell owns the window, the GPU surface, the event loop and
//! input; this file names the window, builds the `NativePlatform` (`platform.rs`), restores
//! the saved session, opens the command-line paths on top of it (files as tabs, a folder as
//! the sidebar root) and hands notewell-core's app to the shell.
//!
//! The session is saved when the window closes (unsaved text included, so closing never asks,
//! as in Windows 11 Notepad), when the loop exits, and every 30 seconds of idle time when it
//! changed. The theme follows the OS while the user's choice is System: each frame and idle
//! pass asks `AppState::poll_system_theme`, and the files under the open tabs are looked at
//! every couple of seconds (`AppState::poll_disk`) from the same places, so a file changed by
//! another program is reloaded or flagged.
//!
//! `NOTEWELL_SCREENSHOT=out.png` (with `NOTEWELL_SCREENSHOT_FRAMES=n`, default 10) paints a
//! few frames, writes the window to the file and exits; that mode neither reads nor writes the
//! session, so the picture depends only on the command line.
//!
//! A panic is saved by the `crash-report` crate in the session's folder; the next start sends it
//! (when the user chose "always") or asks once with the crate's prompt over the app.

mod desktop;
mod platform;
mod search_files;
mod snippet_files;

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use agg_gui::App;
use agg_gui_shell::{Frame, ShellConfig, ShellControl, ShellError, ShellHost};
use notewell_core::workspace::APP_NAME;
use notewell_core::{build_app_with, install_theme_and_fonts, AppState, Workspace};

use platform::NativePlatform;

/// How often an idle app saves a changed session.
const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);

fn main() -> Result<(), ShellError> {
    let screenshot = std::env::var_os("NOTEWELL_SCREENSHOT").map(PathBuf::from);
    let mut config = ShellConfig::new(APP_NAME)
        .with_logical_size(1280.0, 800.0)
        .with_min_logical_size(640.0, 400.0)
        .with_device_label("notewell-native");
    if let Some(path) = &screenshot {
        let frames = std::env::var("NOTEWELL_SCREENSHOT_FRAMES")
            .ok()
            .and_then(|f| f.parse().ok())
            .unwrap_or(10);
        config = config.with_screenshot(path, frames);
    }
    let persist = screenshot.is_none();
    let paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .collect();
    // Panic reports go beside the session (`<config dir>/Notewell`) and are offered on the
    // next start. Release builds carry the ingest key (CRASH_REPORTER_KEY, the release
    // workflow's secret); other builds keep reports but never send them. Screenshot runs
    // touch no saved state and keep no reports.
    let reporter = persist
        .then(platform::session_path)
        .flatten()
        .and_then(|session| session.parent().map(PathBuf::from))
        .map(|dir| {
            crash_report::install(crash_report::Config::new(
                env!("CARGO_PKG_VERSION"),
                option_env!("CRASH_REPORTER_KEY"),
                dir,
            ))
        });
    agg_gui_shell::run(config, move |init| {
        let fonts = install_theme_and_fonts(init.device_scale()).map_err(ShellError::app)?;
        let platform = Rc::new(NativePlatform::new());
        platform.set_window(init.window().clone());
        let workspace = if persist {
            Workspace::load_session(&*platform)
        } else {
            Workspace::new()
        };
        // Reports a previous run left: send them, or ask once (the answer is remembered).
        let mut overlays = Vec::new();
        if let Some(reporter) = &reporter {
            match reporter.next_step() {
                crash_report::NextStep::Send => reporter.send_pending(),
                crash_report::NextStep::Ask(count) => overlays.push(crash_report::prompt::sheet(
                    reporter,
                    APP_NAME,
                    count,
                    std::sync::Arc::clone(&fonts.ui),
                )),
                crash_report::NextStep::Nothing => {}
            }
        }
        let state = AppState::new(workspace, platform, fonts);
        if !paths.is_empty() {
            state.open_paths(&paths);
        }
        let app = build_app_with(state.clone(), overlays);
        let saved = persist.then(|| state.session_json());
        Ok((
            app,
            Host {
                state,
                persist,
                last_check: Instant::now(),
                saved,
            },
        ))
    })
}

/// The app side of the shell loop: per-frame sync and session saving.
struct Host {
    state: AppState,
    /// False in screenshot mode: never touch the saved session.
    persist: bool,
    last_check: Instant,
    /// The session JSON last written (or read), so an unchanged session is not rewritten.
    saved: Option<String>,
}

impl Host {
    fn save_session(&mut self) {
        if !self.persist {
            return;
        }
        let json = self.state.session_json();
        if self.saved.as_deref() != Some(json.as_str()) {
            self.state.platform().save_session(&json);
            self.saved = Some(json);
        }
    }
}

impl ShellHost for Host {
    fn on_frame(&mut self, _app: &mut App, _frame: &Frame) {
        self.state.sync_frame();
    }

    fn on_close_requested(&mut self, _app: &mut App) -> bool {
        self.save_session();
        true
    }

    fn on_idle(&mut self, _app: &mut App, control: &mut ShellControl<'_>) {
        // Follow the OS theme while on System (throttled inside to every couple of seconds);
        // the loop wakes for the window's own theme-changed event.
        self.state.poll_system_theme();
        // Notice files changed or deleted under open tabs (also throttled inside).
        self.state.poll_disk();
        if self.last_check.elapsed() >= AUTOSAVE_EVERY && control.pointer_idle() {
            self.last_check = Instant::now();
            self.save_session();
        }
    }

    fn on_open_files(&mut self, _app: &mut App, paths: Vec<PathBuf>) {
        self.state.open_paths(&paths);
    }

    fn on_exit(&mut self, _app: &mut App) {
        self.save_session();
    }
}
