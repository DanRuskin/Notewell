//! The desktop half of [`super::MemoryPlatform`]: it stands in for the system's file manager
//! and default apps (`Platform::show_in_file_manager`, `Platform::open_in_default_app`) by
//! recording the paths it was handed, so the sidebar menu's tests can read them back.
//!
//! Off until a test turns it on with [`MemoryPlatform::allow_desktop`]: the web demo runs on
//! this platform too, and a browser page has no desktop to hand a path to.

use std::io;
use std::path::{Path, PathBuf};

use super::{not_found, MemoryPlatform, Platform};

/// What a [`MemoryPlatform`] was asked to hand to the desktop.
#[derive(Clone, Debug, Default)]
pub(super) struct DesktopRecord {
    /// Whether there is a desktop at all.
    pub(super) allowed: bool,
    shown: Vec<PathBuf>,
    opened: Vec<PathBuf>,
}

impl MemoryPlatform {
    /// Pretend there is a desktop from now on, recording the paths handed to it.
    pub fn allow_desktop(&self) {
        self.desktop.borrow_mut().allowed = true;
    }

    /// Every path shown in the file manager, oldest first.
    pub fn shown_in_file_manager(&self) -> Vec<PathBuf> {
        self.desktop.borrow().shown.clone()
    }

    /// Every path opened in its default app, oldest first.
    pub fn opened_in_default_app(&self) -> Vec<PathBuf> {
        self.desktop.borrow().opened.clone()
    }

    pub(super) fn record_shown(&self, path: &Path) -> io::Result<()> {
        self.check_handoff(path)?;
        self.desktop.borrow_mut().shown.push(path.to_path_buf());
        Ok(())
    }

    pub(super) fn record_opened(&self, path: &Path) -> io::Result<()> {
        self.check_handoff(path)?;
        self.desktop.borrow_mut().opened.push(path.to_path_buf());
        Ok(())
    }

    /// The errors the native shell gives: no desktop, or nothing at `path`.
    fn check_handoff(&self, path: &Path) -> io::Result<()> {
        if !self.desktop.borrow().allowed {
            return Err(super::no_desktop(path));
        }
        if self.file_stamp(path).is_none() && !self.is_dir(path) {
            return Err(not_found(path));
        }
        Ok(())
    }
}
