//! Where a turn came from, carried by the environment rather than by
//! anything the model could paraphrase.
//!
//! A routine's turn is devpit's, not the person's, and what it may do hangs
//! on that fact. The origin travels as a variable in the turn's
//! environment: the CLI, every tool's process, every subagent and every
//! hook inherits it as-is, and the agent API reads it back with each
//! question — never as a model argument, which is a claim the model makes
//! about itself.

/// The variable that names where the turn a process serves came from, as
/// the chat sets it and everything downstream inherits.
pub const ORIGIN_ENV: &str = "DEVPIT_TURN_ORIGIN";

/// The origin of a routine's turn: the value [`ORIGIN_ENV`] carries.
pub const ROUTINE: &str = "routine";

/// Where the turn this process serves came from, when devpit named one:
/// read off the environment a child or a subagent inherits whole. A value
/// devpit does not say is not an origin.
pub fn of_turn() -> Option<&'static str> {
    (std::env::var(ORIGIN_ENV).as_deref() == Ok(ROUTINE)).then_some(ROUTINE)
}

#[cfg(test)]
#[path = "origin_tests.rs"]
mod tests;
