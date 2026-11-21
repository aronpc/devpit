//! How a routine's turn is assembled: its prompt marked as devpit's message,
//! its origin carried by the environment, and the process that runs it held
//! to the tools it was started with.
//!
//! Apart from `chat.rs`, which is at its ceiling, though none of this is
//! `chat.rs`'s to hold: a routine's turn is not the person's, and the rules
//! that follow from that — the mark that keeps it from counting as their
//! word, the origin every process it spawns inherits, the tool list a
//! resident process must have been started with — are one subject, and they
//! live together here.

use devpit_agentapi::origin::{ORIGIN_ENV, ROUTINE};
use devpit_rpc::TurnFrom;

/// `prompt` as a routine's message: marked as devpit's, above the prompt,
/// because the whole of it is devpit's word — the person wrote the prompt
/// once, when they saved the routine, and nothing they scheduled counts as
/// something they said now.
pub(crate) fn marked(from: Option<&TurnFrom>, prompt: &str) -> String {
    match from {
        Some(TurnFrom::Routine { id }) => {
            let mark = devpit_agentcli::person::by_devpit(&format!(
                "the routine {id}'s turn, as the person scheduled it"
            ));
            format!("{mark}\n\n{prompt}")
        }
        _ => prompt.to_owned(),
    }
}

/// `env` with the turn's origin in it, when the turn is a routine's: the
/// named variable, which every process the CLI spawns — a tool's command, a
/// subagent, a hook — inherits as-is, and which the agent API reads back
/// with every question. A turn that is not a routine's carries no origin at
/// all: the variable is the turn's to set or to clear, never the profile's.
pub(crate) fn with_origin(
    mut env: Vec<(String, String)>,
    from: Option<&TurnFrom>,
) -> Vec<(String, String)> {
    env.retain(|(key, _)| key != ORIGIN_ENV);
    if let Some(TurnFrom::Routine { .. }) = from {
        env.push((ORIGIN_ENV.to_owned(), ROUTINE.to_owned()));
    }
    env
}

#[cfg(test)]
#[path = "routine_turn_tests.rs"]
mod tests;
