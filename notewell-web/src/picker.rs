//! The browser's file picker behind the web build's Open button (`WebPlatform::pick_open_files`).
//!
//! A page cannot ask for paths, and the picker answers later, so opening files in the browser
//! goes the way a drop does: [`open_file_picker`] shows the browser's own picker for any number
//! of files and returns at once (the Open action then opens nothing itself); when the user has
//! chosen, each file's bytes are read once into wasm memory and moved into the platform's
//! memory tree under `/dropped` (`Platform::import_file`, no further copy), and the paths are
//! handed to the app as one `App::on_file_dropped`, which Notewell's drop handling
//! (`notewell_core::ui::file_drop`) opens as it opens paths dropped natively: a picture in the
//! image viewer, anything else as text. The file is let go when its last tab closes
//! (`Platform::release_imported_files`).
//!
//! A file over [`MAX_PICKED_FILE_BYTES`] is not read: the browser says so in an alert, as the
//! status bar is out of reach here.
//!
//! The page has one picker: an `<input type=file>` and its change handler, made on the first
//! Open and kept for the page's life ([`PICKER`]). A handler made per Open would be freed only
//! when it ran, and a cancelled picker never runs it (browsers do not agree on telling a page
//! about a cancel), so each cancel would leak one. The input's value is cleared before every
//! Open, so choosing the same file again still counts as a change.
//!
//! The picker must be shown while the browser still counts the click or key as the user's
//! (transient activation); the Open button and Ctrl+O run inside that window.

use std::cell::RefCell;
use std::rc::Rc;

use agg_gui_web_shell::web_sys;
use notewell_core::{MemoryPlatform, Platform};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// The largest file the picker reads. A file passes through the browser's own buffer, wasm
/// memory (at most 4 GiB in all) and the open document, so a quarter of a gigabyte is about
/// the most a tab can hold with room to spare.
pub const MAX_PICKED_FILE_BYTES: f64 = 256.0 * 1024.0 * 1024.0;

/// The page's one file picker (see the module header).
struct Picker {
    input: web_sys::HtmlInputElement,
    /// Kept so the input's change handler lives as long as the input.
    _on_change: Closure<dyn FnMut(web_sys::Event)>,
}

thread_local! {
    /// The picker, made on the first Open.
    static PICKER: RefCell<Option<Picker>> = const { RefCell::new(None) };
}

/// Show the browser's file picker (see the module header); the chosen files are kept in
/// `files` (the platform's, the same on every call). Nothing happens when the page has no
/// document to make the picker in.
pub fn open_file_picker(files: Rc<MemoryPlatform>) {
    let input = PICKER.with(|cell| {
        let mut picker = cell.borrow_mut();
        if picker.is_none() {
            *picker = make_picker(files);
        }
        picker.as_ref().map(|picker| picker.input.clone())
    });
    if let Some(input) = input {
        input.set_value("");
        input.click();
    }
}

/// The input and its change handler, which reads what was chosen into `files`.
fn make_picker(files: Rc<MemoryPlatform>) -> Option<Picker> {
    let document = web_sys::window().and_then(|w| w.document())?;
    let Ok(input) = document
        .create_element("input")
        .map_err(drop)
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().map_err(drop))
    else {
        warn("notewell: the browser could not make a file picker");
        return None;
    };
    input.set_type("file");
    input.set_multiple(true);
    let chosen = input.clone();
    let on_change = Closure::<dyn FnMut(web_sys::Event)>::new(move |_event: web_sys::Event| {
        let Some(list) = chosen.files() else {
            return;
        };
        let picked: Vec<web_sys::File> = (0..list.length()).filter_map(|i| list.get(i)).collect();
        if !picked.is_empty() {
            wasm_bindgen_futures::spawn_local(read_and_open(picked, Rc::clone(&files)));
        }
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    Some(Picker {
        input,
        _on_change: on_change,
    })
}

/// Read every chosen file, then keep them all in `files` and hand their paths to the app
/// together, as a drop. The keeping and the opening happen in one step, after the last read:
/// a tab closed while the files are read lets go of dropped files no tab shows, which would
/// otherwise include these. A file the browser fails to read is reported to the console and
/// left out; one too large is not read (see the module header).
async fn read_and_open(picked: Vec<web_sys::File>, files: Rc<MemoryPlatform>) {
    let mut read = Vec::with_capacity(picked.len());
    let mut too_large = Vec::new();
    for file in picked {
        if file.size() > MAX_PICKED_FILE_BYTES {
            too_large.push(file.name());
            continue;
        }
        let buffer = match JsFuture::from(file.array_buffer()).await {
            Ok(buffer) => buffer,
            Err(err) => {
                warn(&format!("notewell: could not read {}", file.name()));
                web_sys::console::warn_1(&err);
                continue;
            }
        };
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        drop(buffer);
        read.push((file.name(), bytes));
    }
    if !too_large.is_empty() {
        let limit_mb = MAX_PICKED_FILE_BYTES / (1024.0 * 1024.0);
        let text = format!(
            "Notewell in the browser opens files up to {limit_mb:.0} MB; not opened: {}",
            too_large.join(", ")
        );
        warn(&text);
        if let Some(window) = web_sys::window() {
            // An alert the page cannot show (a sandboxed frame) is only lost; the console has it.
            let _ = window.alert_with_message(&text);
        }
    }
    let mut paths = Vec::with_capacity(read.len());
    for (name, bytes) in read {
        match files.import_file(&name, bytes) {
            Ok(path) => paths.push(path),
            Err(err) => warn(&format!("notewell: could not keep {name}: {err}")),
        }
    }
    if paths.is_empty() {
        return;
    }
    let delivered = agg_gui_web_shell::with_app(|app| app.on_file_dropped(0.0, 0.0, paths));
    if delivered.is_none() {
        warn("notewell: the app was busy; open the files again");
    }
    agg_gui_web_shell::mark_dirty();
}

fn warn(text: &str) {
    web_sys::console::warn_1(&JsValue::from_str(text));
}
