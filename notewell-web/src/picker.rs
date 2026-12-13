//! The browser's file picker behind the web build's Open button (`WebPlatform::pick_open_files`).
//!
//! A page cannot ask for paths, and the picker answers later, so opening files in the browser
//! goes the way a drop does: [`open_file_picker`] shows the browser's own picker for any number
//! of files and returns at once (the Open action then opens nothing itself); when the user has
//! chosen, every file is read and the files are handed to the app as one
//! `App::on_file_data_dropped`, exactly as agg-gui-web-shell delivers files dropped on the
//! canvas. Notewell's drop handling (`notewell_core::ui::file_drop`) keeps each under a path of
//! its own and opens it, a picture in the image viewer and anything else as text.
//!
//! The picker must be shown while the browser still counts the click or key as the user's
//! (transient activation); the Open button and Ctrl+O run inside that window.

use agg_gui_web_shell::agg_gui::DroppedFileData;
use agg_gui_web_shell::web_sys;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

/// Show the browser's file picker (see the module header). Nothing happens when the page has
/// no document to make the picker in.
pub fn open_file_picker() {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(input) = document
        .create_element("input")
        .map_err(drop)
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().map_err(drop))
    else {
        warn("notewell: the browser could not make a file picker");
        return;
    };
    input.set_type("file");
    input.set_multiple(true);
    let chosen = input.clone();
    // Freed once it has run; a picker the user cancels never fires it.
    let on_change = Closure::once_into_js(move |_event: web_sys::Event| {
        let Some(list) = chosen.files() else {
            return;
        };
        let files: Vec<web_sys::File> = (0..list.length()).filter_map(|i| list.get(i)).collect();
        if !files.is_empty() {
            wasm_bindgen_futures::spawn_local(read_and_open(files));
        }
    });
    input.set_onchange(Some(on_change.unchecked_ref()));
    input.click();
}

/// Read every chosen file, then hand them to the app together, as a drop. A file the browser
/// fails to read is reported to the console and left out.
async fn read_and_open(files: Vec<web_sys::File>) {
    let mut read = Vec::with_capacity(files.len());
    for file in files {
        match JsFuture::from(file.array_buffer()).await {
            Ok(buffer) => {
                let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
                read.push(DroppedFileData::new(file.name(), bytes));
            }
            Err(err) => {
                warn(&format!("notewell: could not read {}", file.name()));
                web_sys::console::warn_1(&err);
            }
        }
    }
    if read.is_empty() {
        return;
    }
    let delivered = agg_gui_web_shell::with_app(|app| app.on_file_data_dropped(0.0, 0.0, read));
    if delivered.is_none() {
        warn("notewell: the app was busy; open the files again");
    }
    agg_gui_web_shell::mark_dirty();
}

fn warn(text: &str) {
    web_sys::console::warn_1(&JsValue::from_str(text));
}
