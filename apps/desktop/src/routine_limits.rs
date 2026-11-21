//! What a routine's turn may ask of the agent API: reads, and one claim.
//!
//! A routine's turn is devpit's, not the person's, and the agent API is the
//! door to everything devpit can do — so the limits belong to the door, not
//! to the tool list the turn's chat was started with. They are read off the
//! origin every process of the turn inherited, which holds however deep the
//! process tree grows, and they are asked before any route is walked: a
//! route called by name meets them the same as a tool the model was offered.
//!
//! Every route is classified below, read or write, and a route in neither
//! list is refused: a route new to the API arrives already denied to
//! routines, and saying otherwise is a change to these lists, in the open.

use devpit_agentapi::origin::ROUTINE;

/// The one write a routine's turn may make: claiming a pull request as a
/// card, which is the routine's whole errand. Reserved before the tool
/// itself answers, so the day it arrives nothing else opens with it.
pub(crate) const CLAIM_PULL_REQUEST: &str = "devpit_claim_pull_request";

/// The methods a routine's turn may ask. Each reads, and changes nothing:
/// not a card, not a session, not a file, not the person.
const READS: [&str; 23] = [
    // The board and the projects, as any session reads them.
    "context",
    "board",
    "card",
    "projects",
    // The API's own face, and devpit's.
    "methods",
    "health",
    "status",
    // Sessions, watched: what runs, what it says, what it shows.
    "sessions",
    "screen",
    "transcript",
    // Where a repository stands.
    "repo",
    // A decision read out of the state it is handed.
    "decide",
    "rubric_run",
    // What is kept, listed: reminders, artifacts, routines.
    "reminders",
    "artifacts",
    "schedules",
    // The assistant's morning pages.
    "heartbeat_status",
    "briefing",
    // Devflow, asked what it is: its state, its session's context, its skills.
    "devflow_status",
    "devflow_session",
    "devflow_skills",
    "devflow_skill",
    // What setup would look like — offered, never taken.
    "devflow_offer",
];

/// Every other route the agent API answers, each refused to a routine: each
/// writes something — a card, a session, devpit's settings, the person's
/// words — or decides what is the person's to decide.
const WRITES: [&str; 40] = [
    // The board: cards created, rewritten, moved, run, finished, handed
    // off, spoken about.
    "comment",
    "comment_edit",
    "comment_delete",
    "create",
    "update",
    "move",
    "start_card",
    "finish_card",
    "handoff",
    // Sessions: started, resumed, stopped, spoken into, waited on.
    "start",
    "resume",
    "stop",
    "session_message",
    "session_notify_idle",
    // The person's words, either way: drafted for them, sent for them,
    // wired to Telegram.
    "draft",
    "send_draft",
    "telegram_send",
    // Kept things, changed: reminders set and resolved, artifacts saved,
    // restored, removed, preferences logged.
    "remind",
    "resolve_reminder",
    "artifact_save",
    "artifact_restore",
    "artifact_remove",
    "log",
    // The person's yes, or their device: a project proposed, a pairing
    // asked.
    "propose_project",
    "pair",
    // The project agent: asked, briefed, consulted, proposed to — and its
    // proposals approved or discarded, which spends a person's yes.
    "project_agent_ask",
    "project_agent_brief",
    "project_agent_consult",
    "project_agent_propose",
    "project_agent_proposals",
    // Devflow, made to do: set up, configured, briefed, planned (a merge or
    // a cut, applied), evidence attached, a review run, results published,
    // the gate answered, a stage run.
    "devflow_setup",
    "devflow_set",
    "devflow_brief",
    "devflow_plan",
    "devflow_evidence",
    "devflow_review",
    "devflow_publish",
    "devflow_gate",
    "devflow_stage",
    // A routine proposed: the person schedules, and a routine never
    // schedules another.
    "schedule_propose",
];

/// What a refused question is told first, whatever else it is told.
const REFUSAL: &str = "a routine's turn only reads and claims a pull request as a card";

/// Whether a turn of origin `origin` may ask `method`. A routine's turn —
/// or any process descended from one, which carries the same origin — may
/// read and may claim a pull request; everything else, including a method
/// neither list knows, is refused here, before any route is walked.
pub(crate) fn may_ask(origin: Option<&str>, method: &str) -> Result<(), String> {
    if origin != Some(ROUTINE) {
        return Ok(());
    }
    if READS.contains(&method) || method == CLAIM_PULL_REQUEST {
        return Ok(());
    }
    if WRITES.contains(&method) {
        return Err(format!(
            "{REFUSAL}: `{method}` is the person's to do — ask them"
        ));
    }
    Err(format!("{REFUSAL}: `{method}` is neither of those"))
}

#[cfg(test)]
#[path = "routine_limits_tests.rs"]
mod tests;
