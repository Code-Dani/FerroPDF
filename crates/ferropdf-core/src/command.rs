use crate::document::DocumentSession;
use crate::error::CoreError;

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
    undo_stack: Vec<Box<dyn DocumentCommand>>,
    redo_stack: Vec<Box<dyn DocumentCommand>>,
}

impl CommandHistory {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Executes `command`, clears the redo stack, and pushes onto the undo stack.
    pub fn apply(
        &mut self,
        mut command: Box<dyn DocumentCommand>,
        session: &mut DocumentSession,
    ) -> Result<(), CoreError> {
        command.execute(session)?;
        self.redo_stack.clear();
        self.undo_stack.push(command);
        Ok(())
    }

    pub fn undo(&mut self, session: &mut DocumentSession) -> Result<bool, CoreError> {
        let Some(mut cmd) = self.undo_stack.pop() else {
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
        self.undo_stack.push(cmd);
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
        self.undo_stack.last().map(|c| c.label())
    }

    #[must_use]
    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|c| c.label())
    }
}

/// Example reversible command: rotates a page's view orientation by 90-degree increments.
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
