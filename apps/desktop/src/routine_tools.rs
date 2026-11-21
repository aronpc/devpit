//! The tools a routine's turn runs with: two read-only `gh` commands and
//! the one card claim — and nothing else, on every layer that can refuse.
//!
//! The CLI is started with only these names, the MCP listing offers the
//! routine the claim alone, and the permission prompt each tool call
//! arrives on is answered here rather than put to the person, because
//! nobody is watching a routine. The `gh` that runs is the machine's own,
//! already signed in: no token is read or passed to reach it, and the
//! arguments that reach it carry none of the shell.

use std::sync::Arc;

use devpit_agentapi::origin::{ORIGIN_ENV, ROUTINE};
use devpit_agentcli::control::{Asker, Control, Prompt};
use serde_json::{json, Value};

/// The only tools a routine's turn is offered: `gh`'s two reads of pull
/// requests, as shell rules named by command and subcommand, and the one
/// claim, the only write among them, which picks its own destination. The
/// boards outside and GitHub's own MCP are not here, so they are not
/// offered.
pub(crate) const TOOLS: [&str; 3] = [
    "Bash(gh pr list:*)",
    "Bash(gh pr view:*)",
    "mcp__devpit__devpit_claim_pull_request",
];

/// What a refusal says: the routine's whole allowance, so the model can
/// read why and stay inside it.
const REFUSED: &str =
    "a routine's turn only lists and views pull requests with gh, and claims one as a card";

/// Whether `env` carries a routine's origin: the one fact both halves of
/// the wiring hang on, read the way the resident key and the agent API
/// read it.
fn routine(env: &[(String, String)]) -> bool {
    env.iter()
        .any(|(key, value)| key == ORIGIN_ENV && value == ROUTINE)
}

/// The only tools the turn is offered, when its environment carries a
/// routine's origin: a person's turn names none, and is offered them all.
pub(crate) fn for_origin(env: &[(String, String)]) -> &'static [&'static str] {
    match routine(env) {
        true => &TOOLS,
        false => &[],
    }
}

/// Whether the routine's shell may run `command`: `gh pr list` or
/// `gh pr view`, by name and subcommand, and no argument that carries the
/// shell — no `$`, backtick, `;`, `|`, `&`, redirection or line break — so
/// nothing rides the named command that was not named.
pub(crate) fn shell_runs(command: &str) -> bool {
    if command.contains(['\n', '\r']) {
        return false;
    }
    let mut words = command.split_whitespace();
    let named = matches!(
        (words.next(), words.next(), words.next()),
        (Some("gh"), Some("pr"), Some("list" | "view"))
    );
    named && words.all(|word| !word.contains(['$', '`', ';', '|', '&', '<', '>']))
}

/// Whether a permission prompt for `tool` with `input` is allowed: the two
/// `gh` reads and the claim, and nothing else — a tool the list hides,
/// called by name, is refused here all the same, because the list is an
/// offer, not a door.
pub(crate) fn allows(tool: &str, input: &Value) -> bool {
    if TOOLS.contains(&tool) {
        return true;
    }
    tool == "Bash"
        && input
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(shell_runs)
}

/// The answer a routine's permission prompt gets, in the CLI's own shape:
/// an allow for what the routine may do, and for anything else a denial
/// that says the routine's whole allowance.
pub(crate) fn answer_for(allowed: bool) -> Value {
    match allowed {
        true => json!({ "behavior": "allow" }),
        false => json!({ "behavior": "deny", "message": REFUSED }),
    }
}

/// The asker a routine's turn answers its prompts with, in place of the
/// one that would put them to the person: every prompt is answered here,
/// at once, and nothing is forwarded. A turn that is not a routine's keeps
/// the asker it was given.
pub(crate) fn held(env: &[(String, String)], asking: Asker) -> Asker {
    if !routine(env) {
        return asking;
    }
    Arc::new(move |prompt: Prompt, control: &Control| {
        control.answer(
            &prompt.request_id,
            answer_for(allows(&prompt.tool, &prompt.input)),
        );
        true
    })
}

#[cfg(test)]
#[path = "routine_tools_tests.rs"]
mod tests;
