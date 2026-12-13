//! Files dropped on the window open as tabs, as from the Open dialog: [`FileDrops`] wraps the
//! whole app (`ui/mod.rs`), so a drop anywhere reaches it, bubbling up from the widget under
//! the pointer or offered to the whole tree when nothing there takes it (agg-gui's
//! `App::on_file_dropped`).
//!
//! - **Natively** a drop carries paths (`Event::FileDropped`): they open like the command line's,
//!   a folder becoming the sidebar's root.
//! - **In the browser** a page never sees a path, only names and bytes
//!   (`Event::FileDataDropped`), so each file is first given a path by the platform
//!   (`Platform::import_file`: the web demo keeps it in memory under `/dropped`) and then
//!   opened from there. The web build's Open button delivers the files the browser's picker
//!   chose the same way (`notewell-web`).
//!
//! Whatever a file holds decides its tab: a picture opens in the image viewer, anything else
//! as text (`image_format.rs`).

use agg_gui::{
    DrawCtx, DroppedFileData, Event, EventResult, HAnchor, Rect, Size, VAnchor, Widget, WidgetBase,
};

use super::state::{changed, AppState};

impl AppState {
    /// Open files dropped (or picked) in the browser, whose contents came without paths:
    /// each is kept by the platform under a path of its own, then opened. A file the platform
    /// cannot keep is reported in the status bar; the rest still open.
    pub fn open_dropped_files(&self, files: &[DroppedFileData]) {
        let mut paths = Vec::new();
        let mut failure = None;
        for file in files {
            match self.platform().import_file(&file.name, file.bytes.to_vec()) {
                Ok(path) => paths.push(path),
                Err(err) => failure = Some(format!("Could not open {}: {err}", file.name)),
            }
        }
        if !paths.is_empty() {
            self.open_paths(&paths);
        }
        match failure {
            Some(message) => self.set_message(message),
            None => changed(),
        }
    }
}

/// The pass-through widget around the app that opens dropped files (see the module header).
pub struct FileDrops {
    bounds: Rect,
    children: Vec<Box<dyn Widget>>,
    base: WidgetBase,
    state: AppState,
}

impl FileDrops {
    pub fn new(state: &AppState, child: Box<dyn Widget>) -> FileDrops {
        let mut base = WidgetBase::new();
        base.h_anchor = HAnchor::STRETCH;
        base.v_anchor = VAnchor::STRETCH;
        FileDrops {
            bounds: Rect::default(),
            children: vec![child],
            base,
            state: state.clone(),
        }
    }
}

impl Widget for FileDrops {
    crate::widget_common!("FileDrops");

    fn layout(&mut self, available: Size) -> Size {
        if let Some(child) = self.children.first_mut() {
            let size = child.layout(available);
            child.set_bounds(Rect::new(0.0, 0.0, size.width, size.height));
        }
        available
    }

    fn paint(&mut self, _ctx: &mut dyn DrawCtx) {}

    fn on_event(&mut self, event: &Event) -> EventResult {
        match event {
            Event::FileDropped { paths, .. } => {
                self.state.open_paths(paths);
                EventResult::Consumed
            }
            Event::FileDataDropped { files, .. } => {
                self.state.open_dropped_files(files);
                EventResult::Consumed
            }
            _ => EventResult::Ignored,
        }
    }
}
