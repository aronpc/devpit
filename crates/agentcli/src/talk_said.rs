//! The answer of a turn: how it ended, and what the next one resumes.

use devpit_rpc::{SessionInit, TurnEnd};

/// A turn, and the thread it belongs to on the CLI's side.
pub struct Said {
    pub end: TurnEnd,
    /// The CLI's id for this conversation, to resume it next turn.
    pub session_id: Option<String>,
    /// The last self-description the CLI printed. A background completion can
    /// wake it for a second pass, which prints another.
    pub init: Option<SessionInit>,
    /// The last message the agent wrote, where a rewind to this turn forks.
    pub anchor: Option<String>,
}
