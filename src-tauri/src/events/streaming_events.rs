//! Cell status enum (P1-3) and event helpers.

use serde::{Deserialize, Serialize};

/// Maps to `cells.status` in libSQL.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CellStatus {
    Empty,
    Generating,
    AiDone,
    HumanEdit,
    Stale,
    Error,
}

impl CellStatus {
    pub fn as_db_str(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Generating => "generating",
            Self::AiDone => "ai_done",
            Self::HumanEdit => "human_edit",
            Self::Stale => "stale",
            Self::Error => "error",
        }
    }

    pub fn from_db_str(s: &str) -> Option<Self> {
        match s {
            "empty" => Some(Self::Empty),
            "generating" => Some(Self::Generating),
            "ai_done" => Some(Self::AiDone),
            "human_edit" => Some(Self::HumanEdit),
            "stale" => Some(Self::Stale),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

impl std::fmt::Display for CellStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_db_str())
    }
}
