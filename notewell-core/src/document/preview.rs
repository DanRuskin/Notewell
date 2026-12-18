//! Raster and mesh tabs share the same read-only lifecycle. Delay decoding
//! until first paint so restoring a session only reads the inactive files.
use super::{DiskState, Document, PICTURE_READ_ONLY_REASON};
use crate::encoding::TextEncoding;
use crate::fingerprint::Fingerprint;
use crate::language::Language;
use crate::picture::RasterImage;
use crate::platform::FileStamp;
use crate::text_digest::TextDigest;
use agg_view3d::{decode_mesh, model_format, MeshViewer};
use std::path::Path;

pub(super) enum Preview {
    Image(Box<RasterImage>),
    Model(Box<ModelPreview>),
}

/// Model state belongs to the tab so rebuilding the UI preserves its camera.
pub struct ModelPreview {
    pub format: &'static str,
    pub file_len: u64,
    pub viewer: MeshViewer,
    bytes: Option<Vec<u8>>,
    triangles: usize,
    error: Option<String>,
}

impl ModelPreview {
    /// Zero before the first paint or if the file could not be decoded.
    pub fn triangles(&self) -> usize {
        self.triangles
    }

    pub(crate) fn load(&mut self) -> Result<(), &str> {
        if let Some(bytes) = self.bytes.take() {
            match decode_mesh(self.format, &bytes) {
                Ok(mesh) => {
                    self.triangles = mesh.triangles();
                    self.viewer.set_mesh(Some(mesh));
                }
                Err(reason) => self.error = Some(reason),
            }
        }
        match &self.error {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }
}

impl Preview {
    /// Give the buffer back unchanged when this file belongs in the text editor.
    pub(super) fn open(path: &Path, bytes: Vec<u8>) -> Result<(Self, Fingerprint), Vec<u8>> {
        if let Some(format) = crate::image_format::sniff(&bytes) {
            let base = Fingerprint::of(&bytes);
            return Ok((Self::Image(Box::new(RasterImage::new(format, bytes))), base));
        }
        let Some(format) = model_format(path, &bytes) else {
            return Err(bytes);
        };
        let base = Fingerprint::of(&bytes);
        Ok((
            Self::Model(Box::new(ModelPreview {
                format,
                file_len: bytes.len() as u64,
                viewer: MeshViewer::default(),
                bytes: Some(bytes),
                triangles: 0,
                error: None,
            })),
            base,
        ))
    }
}

impl Document {
    /// A tab with no text buffer to edit, search or save.
    pub fn is_viewer_only(&self) -> bool {
        self.media.is_some()
    }

    pub fn model(&self) -> Option<&ModelPreview> {
        match self.media.as_ref()? {
            Preview::Model(m) => Some(m),
            _ => None,
        }
    }

    pub(crate) fn model_mut(&mut self) -> Option<&mut ModelPreview> {
        match self.media.as_mut()? {
            Preview::Model(m) => Some(m),
            _ => None,
        }
    }

    pub(super) fn set_preview(&mut self, mut preview: Preview, base: Fingerprint) {
        let reason = match &mut preview {
            Preview::Image(image) => {
                if let Some(old) = self.image() {
                    image.viewer = old.viewer;
                }
                PICTURE_READ_ONLY_REASON
            }
            Preview::Model(model) => {
                if let Some(old) = self.model() {
                    model.viewer.options = old.viewer.options;
                    model.viewer.wireframe = old.viewer.wireframe;
                    model.viewer.camera.projection = old.viewer.camera.projection;
                    model.viewer.camera.orbit_mode = old.viewer.camera.orbit_mode;
                }
                "3D models open for viewing only"
            }
        };
        self.media = Some(preview);
        self.base = Some(base);
        self.read_only = true;
        self.read_only_reason = Some(reason.to_owned());
        self.svg = None;
        self.language = Language::Plain;
    }

    pub(super) fn reload_preview(
        &mut self,
        preview: Preview,
        base: Fingerprint,
        stamp: Option<FileStamp>,
    ) {
        {
            let mut st = self.edit.borrow_mut();
            st.text.clear();
            st.text.shrink_to_fit();
            st.cursor = 0;
            st.anchor = 0;
            st.note_text_change();
        }
        self.history.clear();
        self.mark_text_saved(TextDigest::of(b""));
        self.set_preview(preview, base);
        self.encoding = TextEncoding::Utf8;
        self.mixed_endings = false;
        self.original_bytes = None;
        self.disk_stamp = stamp;
        self.seen_stamp = None;
        self.disk = DiskState::InSync;
        self.format_changed = false;
        self.reloads = self.reloads.wrapping_add(1);
        self.note_outside_edit();
    }
}
