use std::collections::HashMap;
use std::path::PathBuf;

use crate::annotation::{AnnotationKind, NormalizedPoint, PageAnnotation};
use crate::error::CoreError;

/// Intrinsic PDF page dimensions in typographic points (1 pt = 1/72 inch).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageDimension {
    pub width_pt: f32,
    pub height_pt: f32,
}

/// Basic metadata extracted from a PDF document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub pdf_version: String,
    pub is_encrypted: bool,
}

/// Page layout presentation modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    ContinuousScroll,
    SinglePage,
    TwoPage,
}

/// Mutable session state for an open PDF tab.
#[derive(Debug, Clone)]
pub struct DocumentSession {
    pub id: u64,
    pub path: PathBuf,
    pub metadata: DocumentMetadata,
    pub pages: Vec<PageDimension>,
    pub page_rotations: Vec<u16>,
    pub annotations: Vec<PageAnnotation>,
    pub form_values: HashMap<String, String>,
    pub current_page: usize,
    pub zoom: f32,
    pub view_mode: ViewMode,
    pub is_dirty: bool,
}

impl DocumentSession {
    pub const MIN_ZOOM: f32 = 0.1;
    pub const MAX_ZOOM: f32 = 16.0;

    #[must_use]
    pub fn new(
        id: u64,
        path: PathBuf,
        metadata: DocumentMetadata,
        pages: Vec<PageDimension>,
    ) -> Self {
        let count = pages.len();
        Self {
            id,
            path,
            metadata,
            pages,
            page_rotations: vec![0; count],
            annotations: Vec::new(),
            form_values: HashMap::new(),
            current_page: 0,
            zoom: 1.0,
            view_mode: ViewMode::ContinuousScroll,
            is_dirty: false,
        }
    }

    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    #[must_use]
    pub fn page_rotation(&self, page_index: usize) -> Option<u16> {
        self.page_rotations.get(page_index).copied()
    }

    #[must_use]
    pub fn annotations_for_page(&self, page_index: usize) -> Vec<PageAnnotation> {
        self.annotations
            .iter()
            .filter(|a| a.page_index == page_index)
            .cloned()
            .collect()
    }

    pub fn set_form_value(&mut self, field_id: String, value: String) {
        if value.is_empty() {
            self.form_values.remove(&field_id);
        } else {
            self.form_values.insert(field_id, value);
        }
        self.is_dirty = !self.annotations.is_empty() || !self.form_values.is_empty();
    }

    pub fn add_annotation(&mut self, annotation: PageAnnotation) -> Result<(), CoreError> {
        if annotation.page_index >= self.pages.len() {
            return Err(CoreError::PageOutOfBounds {
                index: annotation.page_index,
                total: self.pages.len(),
            });
        }
        self.annotations.push(annotation);
        self.is_dirty = true;
        Ok(())
    }

    pub fn remove_annotation_by_id(&mut self, id: u64) -> bool {
        let before = self.annotations.len();
        self.annotations.retain(|a| a.id != id);
        let removed = self.annotations.len() != before;
        if removed {
            self.is_dirty = !self.annotations.is_empty() || !self.form_values.is_empty();
        }
        removed
    }

    pub fn update_annotation_text(&mut self, id: u64, new_text: String) -> bool {
        for ann in &mut self.annotations {
            if ann.id == id {
                match &mut ann.kind {
                    AnnotationKind::StickyNote { text, .. }
                    | AnnotationKind::TextBox { text, .. } => {
                        *text = new_text;
                        self.is_dirty = true;
                        return true;
                    }
                    AnnotationKind::Highlight { .. } | AnnotationKind::Ink { .. } => {}
                }
            }
        }
        false
    }

    pub fn move_annotation(&mut self, id: u64, new_pos: NormalizedPoint) -> bool {
        for ann in &mut self.annotations {
            if ann.id == id {
                match &mut ann.kind {
                    AnnotationKind::StickyNote { pos, .. }
                    | AnnotationKind::TextBox { pos, .. } => {
                        *pos = new_pos;
                        self.is_dirty = true;
                        return true;
                    }
                    AnnotationKind::Highlight { .. } | AnnotationKind::Ink { .. } => {}
                }
            }
        }
        false
    }

    pub fn set_current_page(&mut self, page_index: usize) -> Result<(), CoreError> {
        if page_index >= self.pages.len() {
            return Err(CoreError::PageOutOfBounds {
                index: page_index,
                total: self.pages.len(),
            });
        }
        self.current_page = page_index;
        Ok(())
    }

    pub fn set_zoom(&mut self, zoom: f32) -> Result<(), CoreError> {
        if !zoom.is_finite() || zoom <= 0.0 {
            return Err(CoreError::InvalidZoom(zoom));
        }
        self.zoom = zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        Ok(())
    }

    pub fn rotate_page_view(&mut self, page_index: usize, delta_deg: i16) -> Result<(), CoreError> {
        let total = self.page_rotations.len();
        let rot = self
            .page_rotations
            .get_mut(page_index)
            .ok_or(CoreError::PageOutOfBounds {
                index: page_index,
                total,
            })?;
        let next = (i32::from(*rot) + i32::from(delta_deg)).rem_euclid(360);
        *rot = next as u16;
        Ok(())
    }
}
