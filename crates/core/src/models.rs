use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Maximum allowed character length for a note title.
pub const MAX_TITLE_LEN: usize = 500;

/// A persisted note item used by the boilerplate demo workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub completed: bool,
    pub created_at: i64,
}

/// Validated input for creating a new [`Note`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNote {
    title: String,
}

impl NewNote {
    /// Creates a validated note title, rejecting blank or overly long strings.
    pub fn try_new(title: impl Into<String>) -> Result<Self, CoreError> {
        let trimmed = title.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(CoreError::Validation(
                "note title cannot be empty".to_owned(),
            ));
        }
        if trimmed.chars().count() > MAX_TITLE_LEN {
            return Err(CoreError::Validation(format!(
                "note title exceeds {MAX_TITLE_LEN} characters"
            )));
        }
        Ok(Self { title: trimmed })
    }

    /// Returns the trimmed note title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_note_title_rejects_blank() {
        let result = NewNote::try_new("   \t\n ");
        assert!(matches!(result, Err(CoreError::Validation(_))));
    }

    #[test]
    fn test_note_title_trims_whitespace() {
        let note = NewNote::try_new("  Ship GPUI app  ");
        assert_eq!(
            note.map(|n| n.title().to_owned()),
            Ok("Ship GPUI app".to_owned())
        );
    }

    #[test]
    fn test_note_title_rejects_too_long() {
        let oversized = "a".repeat(MAX_TITLE_LEN + 1);
        let result = NewNote::try_new(oversized);
        assert!(matches!(result, Err(CoreError::Validation(_))));
    }
}
