use std::collections::VecDeque;

use crate::annotation::PageAnnotation;
use crate::document::DocumentSession;
use crate::error::CoreError;

const MAX_UNDO_HISTORY: usize = 250;

/// Reversible editing or view command operating on a [`DocumentSession`].
pub trait DocumentCommand: std::fmt::Debug + Send + Sync {
    /// Human-readable description shown in Undo/Redo menus.
    fn label(&self) -> &str;

    /// Applies the command forward.
    fn execute(&mut self, session: &mut DocumentSession) -> Result<(), CoreError>;

    /// Reverts the command cleanly.
    fn undo(&mut self, session: &mut DocumentSession) -> Result<(), CoreError>;
}

/// Bounded undo/redo stack for document editing operations.
#[derive(Debug, Default)]
pub struct CommandHistory {
    undo_stack: VecDeque<Box<dyn DocumentCommand>>,
    redo_stack: Vec<Box<dyn DocumentCommand>>,
}

impl CommandHistory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Executes `command`, clears the redo stack, and pushes onto the bounded undo stack.
    pub fn apply(
        &mut self,
        mut command: Box<dyn DocumentCommand>,
        session: &mut DocumentSession,
    ) -> Result<(), CoreError> {
        command.execute(session)?;
        self.redo_stack.clear();
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(command);
        Ok(())
    }

    pub fn undo(&mut self, session: &mut DocumentSession) -> Result<bool, CoreError> {
        let Some(mut cmd) = self.undo_stack.pop_back() else {
            return Ok(false);
        };
        cmd.undo(session)?;
        self.redo_stack.push(cmd);
        Ok(true)
    }

    pub fn redo(&mut self, session: &mut DocumentSession) -> Result<bool, CoreError> {
        let Some(mut cmd) = self.redo_stack.pop() else {
            return Ok(false);
        };
        cmd.execute(session)?;
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(cmd);
        Ok(true)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    #[must_use]
    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.back().map(|c| c.label())
    }

    #[must_use]
    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|c| c.label())
    }
}

/// Reversible command: rotates a page's view orientation by 90-degree increments.
#[derive(Debug)]
pub struct RotateViewCommand {
    pub page_index: usize,
    pub delta_deg: i16,
}

impl DocumentCommand for RotateViewCommand {
    fn label(&self) -> &str {
        "Rotate Page View"
    }

    fn execute(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        session.rotate_page_view(self.page_index, self.delta_deg)
    }

    fn undo(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        session.rotate_page_view(self.page_index, -self.delta_deg)
    }
}

/// Reversible command: adds a single annotation (drawing, highlight, note, text, signature).
#[derive(Debug)]
pub struct AddAnnotationCommand {
    pub annotation: PageAnnotation,
}

impl DocumentCommand for AddAnnotationCommand {
    fn label(&self) -> &str {
        "Add Annotation"
    }

    fn execute(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        session.add_annotation(self.annotation.clone())
    }

    fn undo(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        session.remove_annotation_by_id(self.annotation.id);
        Ok(())
    }
}

/// Reversible command: removes a single annotation by its ID.
#[derive(Debug)]
pub struct RemoveAnnotationCommand {
    pub id: u64,
    removed: Option<PageAnnotation>,
}

impl RemoveAnnotationCommand {
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self { id, removed: None }
    }
}

impl DocumentCommand for RemoveAnnotationCommand {
    fn label(&self) -> &str {
        "Remove Annotation"
    }

    fn execute(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        self.removed = session
            .annotations
            .iter()
            .find(|a| a.id == self.id)
            .cloned();
        session.remove_annotation_by_id(self.id);
        Ok(())
    }

    fn undo(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        if let Some(ann) = self.removed.clone() {
            session.add_annotation(ann)?;
        }
        Ok(())
    }
}

/// Reversible command: clears all annotations on a given page.
#[derive(Debug)]
pub struct ClearPageAnnotationsCommand {
    pub page_index: usize,
    removed: Vec<PageAnnotation>,
}

impl ClearPageAnnotationsCommand {
    #[must_use]
    pub const fn new(page_index: usize) -> Self {
        Self {
            page_index,
            removed: Vec::new(),
        }
    }
}

impl DocumentCommand for ClearPageAnnotationsCommand {
    fn label(&self) -> &str {
        "Clear Page Annotations"
    }

    fn execute(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        if self.page_index >= session.page_count() {
            return Err(CoreError::PageOutOfBounds {
                index: self.page_index,
                total: session.page_count(),
            });
        }
        self.removed = session.annotations_for_page(self.page_index);
        session
            .annotations
            .retain(|a| a.page_index != self.page_index);
        session.is_dirty = true;
        Ok(())
    }

    fn undo(&mut self, session: &mut DocumentSession) -> Result<(), CoreError> {
        for ann in &self.removed {
            session.annotations.push(ann.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::{AnnotationColor, AnnotationKind, NormalizedPoint};
    use crate::document::{DocumentMetadata, PageDimension};
    use std::path::PathBuf;

    fn dummy_session() -> DocumentSession {
        DocumentSession::new(
            1,
            PathBuf::from("test.pdf"),
            DocumentMetadata::default(),
            vec![PageDimension {
                width_pt: 595.0,
                height_pt: 842.0,
            }],
        )
    }

    #[test]
    fn undo_and_redo_rotate_view() {
        let mut session = dummy_session();
        let mut history = CommandHistory::new();

        history
            .apply(
                Box::new(RotateViewCommand {
                    page_index: 0,
                    delta_deg: 90,
                }),
                &mut session,
            )
            .expect("apply failed");
        assert_eq!(session.page_rotation(0), Some(90));
        assert!(history.can_undo());

        assert!(history.undo(&mut session).expect("undo failed"));
        assert_eq!(session.page_rotation(0), Some(0));
        assert!(history.can_redo());

        assert!(history.redo(&mut session).expect("redo failed"));
        assert_eq!(session.page_rotation(0), Some(90));
    }

    #[test]
    fn undo_and_redo_annotations() {
        let mut session = dummy_session();
        let mut history = CommandHistory::new();

        let ann = PageAnnotation {
            id: 42,
            page_index: 0,
            kind: AnnotationKind::TextBox {
                pos: NormalizedPoint::clamped(0.2, 0.3),
                text: "Hello FerroPDF".to_owned(),
                font_size_pt: 14.0,
                color: AnnotationColor::Blue,
            },
        };

        history
            .apply(
                Box::new(AddAnnotationCommand {
                    annotation: ann.clone(),
                }),
                &mut session,
            )
            .expect("add annotation");
        assert_eq!(session.annotations.len(), 1);

        history
            .apply(Box::new(ClearPageAnnotationsCommand::new(0)), &mut session)
            .expect("clear page");
        assert!(session.annotations.is_empty());

        history.undo(&mut session).expect("undo clear");
        assert_eq!(session.annotations.len(), 1);

        history.undo(&mut session).expect("undo add");
        assert!(session.annotations.is_empty());

        history.redo(&mut session).expect("redo add");
        assert_eq!(session.annotations.len(), 1);

        assert!(session.update_annotation_text(42, "Modificato".to_owned()));
        assert!(session.move_annotation(42, NormalizedPoint::clamped(0.5, 0.6)));

        history
            .apply(Box::new(RemoveAnnotationCommand::new(42)), &mut session)
            .expect("remove single annotation");
        assert!(session.annotations.is_empty());

        history.undo(&mut session).expect("undo remove single");
        assert_eq!(session.annotations.len(), 1);
    }
}
