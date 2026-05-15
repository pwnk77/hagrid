//! Validates cell status transitions (P1-3 subset for MVP).

use crate::events::streaming_events::CellStatus;

#[derive(Debug, Clone)]
pub enum StatusTransitionError {
    Invalid { from: CellStatus, to: CellStatus },
}

impl std::fmt::Display for StatusTransitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid { from, to } => {
                write!(f, "invalid cell status transition: {} → {}", from, to)
            }
        }
    }
}

pub fn can_transition(from: &CellStatus, to: &CellStatus) -> Result<(), StatusTransitionError> {
    let ok = matches!(
        (from, to),
        (CellStatus::Empty, CellStatus::Generating)
            | (CellStatus::Empty, CellStatus::HumanEdit)
            | (CellStatus::Generating, CellStatus::HumanEdit)
            | (CellStatus::Generating, CellStatus::AiDone)
            | (CellStatus::Generating, CellStatus::Error)
            | (CellStatus::Generating, CellStatus::Empty)
            | (CellStatus::AiDone, CellStatus::Generating)
            | (CellStatus::AiDone, CellStatus::HumanEdit)
            | (CellStatus::AiDone, CellStatus::Stale)
            | (CellStatus::HumanEdit, CellStatus::Generating)
            | (CellStatus::HumanEdit, CellStatus::Stale)
            | (CellStatus::Stale, CellStatus::Generating)
            | (CellStatus::Error, CellStatus::Generating)
    );
    if ok {
        Ok(())
    } else {
        Err(StatusTransitionError::Invalid {
            from: from.clone(),
            to: to.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_to_generating_ok() {
        assert!(can_transition(&CellStatus::Empty, &CellStatus::Generating).is_ok());
    }

    #[test]
    fn ai_done_to_generating_ok() {
        assert!(can_transition(&CellStatus::AiDone, &CellStatus::Generating).is_ok());
    }

    #[test]
    fn empty_to_ai_done_invalid() {
        assert!(can_transition(&CellStatus::Empty, &CellStatus::AiDone).is_err());
    }
}
