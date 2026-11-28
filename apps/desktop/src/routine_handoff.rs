//! A routine's letter, out of devpit's hands exactly once. The handoff is
//! marked on disk before the turn starts, so a devpit that falls over
//! between the handoff and the turn's end — the callback that would have
//! closed the run died with it — finds the mark on its way back in and
//! closes the run as one whose end was never heard: counted against the
//! day, no failure, and the same prompt never sent twice.

use std::path::Path;

use devpit_core::Store;
use devpit_rpc::{Ask, Conversation, ErrorCode, Kept, RpcError, TurnEnd, TurnFrom};

use super::{bus, APP};
use crate::routine_history::All;
use crate::routine_runs::Runs;

/// A routine's letter: not a `Letter`, never queued and never joined to
/// another — it goes straight to the conversation its execution opened, so
/// twenty routines due in one second are twenty conversations, twenty turns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoutineLetter {
    /// The orchestrator whose routine runs.
    pub project: String,
    /// The execution's own id, on disk before the handoff.
    pub execution: String,
    /// The conversation opened for this execution alone.
    pub conversation: String,
    /// The routine's id, which the turn carries as its origin.
    pub routine: String,
    /// What the person wrote, once, when they saved the routine.
    pub prompt: String,
}

/// What delivering a routine's letter came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoutineDeliveryResult {
    /// Out: its turn runs, and `settled` is called with how it ended.
    Delivered,
    /// Its own turn, from the tick that handed it, still runs: this one
    /// waits, and nothing counts.
    Busy,
    /// The mark refused it — the routine paused, deleted, or its attempt
    /// replaced between the step and the mark: no turn begins, nothing
    /// counts, and the state stands as the person left it.
    Refused,
    /// It never left: the pending stays for the retry, and the failure
    /// counts.
    Failed,
}

/// What a handed letter came to, as the durable state takes it.
pub(crate) enum Outcome {
    /// The turn ran and ended — errored or answered, as it says.
    Ended(TurnEnd),
    /// It never left devpit's hands.
    NeverLeft,
    /// The conversation had a turn of its own between the claim and this
    /// one: the letter waits for its end, and nothing counts.
    Waited,
}

/// The turn a routine's letter is delivered as: in its execution's own
/// conversation — never the chat the person last opened — and marked with
/// the routine it runs, which is the origin its tools are held to.
pub(crate) fn routine_ask(
    letter: &RoutineLetter,
    history: &Conversation,
    orchestrator: Option<&str>,
    root: &str,
) -> Result<Ask, String> {
    crate::remote_talk::ask_of(
        history,
        orchestrator,
        root,
        &letter.prompt,
        Some(TurnFrom::Routine {
            id: letter.routine.clone(),
        }),
    )
}

/// Delivers `letter` as its execution's own turn, and answers what the
/// delivery came to. `handed` runs once, before the turn starts: its write
/// is what the delivery stands on — until the attempt is marked out on
/// disk the turn does not begin, and once it is, no devpit that comes back
/// after a fall hands the same prompt again. A `handed` that errs — the
/// mark refused the letter: the routine paused, deleted, or its attempt
/// replaced since the step — sends no turn, counts nothing and settles
/// nothing. `settled` is called once,
/// when the turn ends: with its end when it ran — errored or answered —
/// with nothing when the letter never arrived, and with
/// [`Outcome::Waited`] when the conversation had a turn of its own, in
/// which case nothing counts and the mark comes off for the retry.
pub(crate) fn deliver_routine(
    letter: RoutineLetter,
    handed: impl FnOnce() -> Result<(), String>,
    settled: impl FnOnce(Outcome) + Send + 'static,
) -> RoutineDeliveryResult {
    let Some(app) = APP.get() else {
        return RoutineDeliveryResult::Failed;
    };
    let (conversation, execution) = (letter.conversation.clone(), letter.execution.clone());
    deliver_in_order(
        &letter.execution,
        || {
            crate::remote_talk::where_of(&letter.project, &letter.conversation).and_then(
                |(history, orchestrator, root)| {
                    routine_ask(
                        &letter,
                        &history,
                        orchestrator.as_deref(),
                        &root.display().to_string(),
                    )
                },
            )
        },
        handed,
        move |ask| {
            tauri::async_runtime::spawn(async move {
                let ran = crate::channel_talk::turn_in(app, &conversation, ask).await;
                match ran {
                    Ok(end) => settled(Outcome::Ended(end)),
                    // The conversation had a turn between the claim and this
                    // one: the letter waits for its end, and nothing counts.
                    Err(err) if matches!(err.code, ErrorCode::Conflict | ErrorCode::Busy) => {
                        settled(Outcome::Waited)
                    }
                    Err(_) => settled(Outcome::NeverLeft),
                }
                // Held until the state took the end, so a clock that comes
                // in between sees the delivery alive and closes nothing of
                // it.
                bus().unclaim(&execution);
            });
        },
    )
}

/// One letter's delivery, in the one order it keeps: the execution claimed
/// on the bus, the turn built, the handoff marked, and only then the turn
/// sent. The send is handed in — production spawns the chat's turn — so
/// the order itself is what a test can hold: a refused handoff reaches no
/// send at all, and the claim it leaves behind comes off.
fn deliver_in_order(
    execution: &str,
    turn: impl FnOnce() -> Result<Ask, String>,
    handed: impl FnOnce() -> Result<(), String>,
    send: impl FnOnce(Ask),
) -> RoutineDeliveryResult {
    if !bus().claim(execution) {
        return RoutineDeliveryResult::Busy;
    }
    let Ok(ask) = turn() else {
        bus().unclaim(execution);
        return RoutineDeliveryResult::Failed;
    };
    if handed().is_err() {
        bus().unclaim(execution);
        return RoutineDeliveryResult::Refused;
    }
    send(ask);
    RoutineDeliveryResult::Delivered
}

/// The handoff reached the chat: `attempt` marked out on disk, under the
/// one hand, before the turn starts — the durable half of the claim the
/// bus holds in memory, which a restart leaves empty. Marking out is the
/// last look at the routine: paused, deleted, or no longer on this
/// attempt since the step handed it, the mark refuses — no turn of a
/// routine the person stopped ever begins.
pub(crate) fn marked(
    store: &Store,
    folder: &Path,
    id: &str,
    attempt: &str,
) -> Result<(), RpcError> {
    mark(store, folder, id, attempt, true)
}

/// A turn that never began gives the mark back: the letter waits, and the
/// next clock hands the same attempt again.
pub(crate) fn unmarked(
    store: &Store,
    folder: &Path,
    id: &str,
    attempt: &str,
) -> Result<(), RpcError> {
    mark(store, folder, id, attempt, false)
}

/// The attempt's delivered mark, set as `out` says, in the one write the
/// boundary holds for the whole step, under the one hand — so no settle
/// or clock step reads between its read and its write. Marking out is
/// refused, with nothing written, when the routine no longer stands to be
/// handed — the step's hand let go before the bus took the letter, and in
/// that gap the person may have paused or deleted it, or its one
/// execution been replaced by another attempt. Taking the mark off stays
/// tolerant: the run it marked may since have closed.
fn mark(store: &Store, folder: &Path, id: &str, attempt: &str, out: bool) -> Result<(), RpcError> {
    crate::schedules_boundary::rework_kept(store, folder, |all, runs, _history| {
        let stands = all.iter().any(|kept| kept.id == id && !kept.paused)
            && runs
                .of
                .get(id)
                .and_then(|one| one.pending.as_ref())
                .is_some_and(|pending| pending.attempt == attempt);
        if out && !stands {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "the routine was paused, deleted, or its execution replaced before the turn",
            ));
        }
        if let Some(pending) = runs
            .of
            .get_mut(id)
            .and_then(|one| one.pending.as_mut())
            .filter(|pending| pending.attempt == attempt)
        {
            pending.delivered = out;
        }
        Ok(())
    })
    .map(|_| ())
}

/// Every execution whose letter went out and whose end was never heard —
/// devpit fell over between the handoff and the turn's end — closed
/// rather than resent: the day counts one delivered run, the streak of
/// failures stays as it stands, and the routine moves on to its next
/// time. A delivery this devpit still holds is alive — its end is on its
/// way — and is left alone; a pause of devpit's holds the closing as it
/// holds the letters. The state arrives already under the one hand: this
/// is the clock's own step within it, and it takes no hand of its own.
pub(crate) fn close_unheard(
    all: &mut [Kept],
    runs: &mut Runs,
    history: &mut All,
    window: (&str, i32),
    devpit_paused: bool,
    now: i64,
) {
    if devpit_paused {
        return;
    }
    // A run whose routine is gone — deleted while it waited, by a devpit
    // older than the one that drops the run with the deletion — is never a
    // delivery again: discarded here, or it holds a slot of the day for
    // good.
    runs.of
        .retain(|id, _| all.iter().any(|kept| kept.id == *id));
    for kept in all.iter_mut() {
        let Some(pending) = runs
            .of
            .get(&kept.id)
            .and_then(|one| one.pending.clone())
            .filter(|pending| pending.delivered)
        else {
            continue;
        };
        if !bus().claim(&pending.attempt) {
            continue;
        }
        bus().unclaim(&pending.attempt);
        crate::routine_runs::unknown(runs, history, kept, window, now);
    }
}

#[cfg(test)]
#[path = "routine_handoff_tests.rs"]
mod tests;
