//! A search across a folder under way (`folder_search.rs`), behind one [`Running::poll`] for the
//! UI to call each frame.
//!
//! Where the platform's files can be read from a thread (`Platform::search_files`), one
//! `std::thread` runs the search and sends what it finds over a channel. Elsewhere, and always
//! in the browser, `poll` itself searches for [`POLL_BUDGET`]. Both give the same results in the
//! same order.
//!
//! Dropping a [`Running`] cancels it without waiting: the thread sees the flag (or the closed
//! channel) after [`THREAD_STEP`] and whatever cannot be interrupted then (reading one file, or
//! one call of the regex engine; see `folder_search.rs`), and ends by itself. A thread that ends
//! without finishing (a panic) closes the channel, which ends the search as failed.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;

use web_time::Duration;

use super::{FileMatches, FolderSearch, PlatformFiles, SearchFiles, Summary};
use crate::platform::Platform;

/// How long a [`Running::poll`] searches where there is no thread to do it.
pub const POLL_BUDGET: Duration = Duration::from_millis(6);

/// How often the thread sends what it has and looks whether it is cancelled.
const THREAD_STEP: Duration = Duration::from_millis(25);

/// What the thread found in one step, and how far it has got.
struct Batch {
    found: Vec<FileMatches>,
    summary: Summary,
}

enum Mode {
    /// A thread searches.
    Thread {
        batches: Receiver<Batch>,
        cancel: Arc<AtomicBool>,
    },
    /// Each poll searches.
    Polled {
        search: Box<FolderSearch>,
        files: Box<dyn SearchFiles>,
    },
    /// Nothing is left to do.
    Ended,
}

/// A search under way; dropping it cancels it (see the module header).
pub struct Running {
    mode: Mode,
    summary: Summary,
    failed: bool,
}

impl Running {
    /// Run `search` over `platform`'s files, on a thread where they allow it.
    pub fn start(platform: &Rc<dyn Platform>, search: FolderSearch) -> Running {
        match platform.search_files() {
            // The browser has no threads to spawn, whatever its platform says.
            Some(files) if !cfg!(target_arch = "wasm32") => Running::on_thread(files, search),
            _ => Running::polled(Box::new(PlatformFiles(Rc::clone(platform))), search),
        }
    }

    /// Run `search` over `files` on a thread of its own (never in the browser). The search has
    /// failed from the start when the system will not make one.
    pub fn on_thread(files: Arc<dyn SearchFiles + Send + Sync>, search: FolderSearch) -> Running {
        let (sender, batches) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&cancel);
        let thread = std::thread::Builder::new()
            .name("notewell-folder-search".to_owned())
            .spawn(move || search_all(&*files, search, &cancelled, &sender));
        // A thread that was not made has dropped the sender: the first poll sees that.
        drop(thread);
        Running::new(Mode::Thread { batches, cancel })
    }

    /// Run `search` over `files` a piece at each [`poll`](Self::poll).
    pub fn polled(files: Box<dyn SearchFiles>, search: FolderSearch) -> Running {
        Running::new(Mode::Polled {
            search: Box::new(search),
            files,
        })
    }

    fn new(mode: Mode) -> Running {
        Running {
            mode,
            summary: Summary::default(),
            failed: false,
        }
    }

    /// The files with matches found since the last poll, in the tree's order. Never waits for
    /// the thread. Call it until [`Summary::done`].
    pub fn poll(&mut self) -> Vec<FileMatches> {
        let mut found = Vec::new();
        match &mut self.mode {
            Mode::Thread { batches, .. } => loop {
                match batches.try_recv() {
                    Ok(batch) => {
                        found.extend(batch.found);
                        self.summary = batch.summary;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.failed = !self.summary.done;
                        self.summary.done = true;
                        break;
                    }
                }
            },
            Mode::Polled { search, files } => {
                found = search.step(&**files, POLL_BUDGET);
                self.summary = search.summary();
            }
            Mode::Ended => {}
        }
        if self.summary.done {
            self.mode = Mode::Ended;
        }
        found
    }

    /// How far the search had got at the last [`poll`](Self::poll).
    pub fn summary(&self) -> Summary {
        self.summary
    }

    /// Whether the search ended before it finished (its thread panicked or could not be made);
    /// [`Summary::done`] is set then too.
    pub fn failed(&self) -> bool {
        self.failed
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Mode::Thread { cancel, .. } = &self.mode {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// The thread: search until done, cancelled, or nobody is listening.
fn search_all(
    files: &dyn SearchFiles,
    mut search: FolderSearch,
    cancelled: &AtomicBool,
    sender: &Sender<Batch>,
) {
    while !cancelled.load(Ordering::Relaxed) {
        let found = search.step(files, THREAD_STEP);
        let summary = search.summary();
        if sender.send(Batch { found, summary }).is_err() || summary.done {
            return;
        }
    }
}
