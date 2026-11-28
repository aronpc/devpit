//! The clock's hand to the session bus: pauses before everything and no due
//! time moved under them, one execution per routine whatever piled up, a
//! busy or failed delivery retried as the same turn, a refused handoff
//! settling nothing while a failed one counts, the turn itself in its
//! execution's own conversation with its routine's origin — and the whole
//! step, closing and letters, under one hand and in one write.

use devpit_core::Store;
use devpit_rpc::{Cadence, Conversation, Routine, TurnEnd, TurnFrom};

use super::{after_handoff, landed, letter, step};
use crate::routine_runs;
use crate::session_bus::{self, routine_handoff};
use routine_handoff::RoutineDeliveryResult;

/// Friday 2026-11-13, 00:00 UTC.
const FRIDAY: i64 = 1_794_528_000;
const MINUTE: i64 = 60;
/// The window's zone, as the window last said it.
const ZONE: (&str, i32) = ("America/Sao_Paulo", -180);

/// A store and its orchestrator's folder.
fn state() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("tmp");
    let store = Store::open(&dir.path().join("state.db")).expect("store");
    (dir, store)
}

/// One free prompt every five minutes, the least there is.
fn every_five() -> Routine {
    Routine::Prompt {
        prompt: "Read the CI of every open pull request and tell me what fails.".to_owned(),
        cadence: Cadence::Interval { every_minutes: 5 },
    }
}

/// One free prompt routine saved as the person saves one, due at its first
/// time. Answers its id and when it is due.
fn saved_five(store: &Store, folder: &std::path::Path, now: i64) -> (String, i64) {
    let id = crate::schedules_boundary::routine_saved(store, folder, None, every_five(), now)
        .expect("saved");
    let due = next_at(store, folder, &id).expect("a next run");
    (id, due)
}

/// The routine's next time, as the disk keeps it.
fn next_at(store: &Store, folder: &std::path::Path, id: &str) -> Option<i64> {
    crate::schedules_boundary::routines(store, folder)
        .iter()
        .find(|kept| kept.id == id)
        .expect("the routine")
        .next_at
}

/// A conversation as the window hands one nobody spoke in: its id, and
/// nothing else — which is what a routine's execution opens.
fn fresh(id: &str) -> Conversation {
    Conversation {
        id: id.to_owned(),
        project_id: "project_1".to_owned(),
        card_id: None,
        card_title: None,
        card_on_board: false,
        profile: String::new(),
        model: None,
        permission: None,
        effort: None,
        cwd: None,
        session_id: None,
        messages: Vec::new(),
        older: false,
        cost_usd: 0.0,
        context: None,
        rewindable: Vec::new(),
        created_at: 0.0,
    }
}

#[test]
fn a_paused_devpit_or_routine_delivers_no_prompt_and_changes_no_due_time() {
    let (dir, store) = state();
    let folder = dir.path();
    let (id, due) = saved_five(&store, folder, FRIDAY);

    // Devpit paused: nothing delivered, no execution opened, no due time
    // moved — on disk any more than in the list.
    let ones = step(&store, folder, ZONE, true, due + 5 * MINUTE).expect("step");
    assert!(ones.is_empty(), "a paused devpit delivers nothing");
    assert!(
        routine_runs::read(&store, folder).of.is_empty(),
        "no execution was opened under the pause"
    );
    assert_eq!(
        next_at(&store, folder, &id),
        Some(due),
        "the pause moved no due time"
    );

    // The routine itself paused: the same nothing.
    crate::schedules_boundary::routine_paused(&store, folder, &id, true, due).expect("paused");
    let ones = step(&store, folder, ZONE, false, due + 10 * MINUTE).expect("step");
    assert!(ones.is_empty(), "a paused routine delivers nothing");
    assert!(routine_runs::read(&store, folder).of.is_empty());
    assert_eq!(
        next_at(&store, folder, &id),
        Some(due),
        "a paused routine keeps the due time it had"
    );

    // Neither pause: the same clock delivers, which is what the two above
    // are measured against.
    crate::schedules_boundary::routine_paused(&store, folder, &id, false, due + 10 * MINUTE)
        .expect("resumed");
    let ones = step(&store, folder, ZONE, false, due + 10 * MINUTE).expect("step");
    assert_eq!(ones.len(), 1, "a due routine with no pause delivers");
}

#[test]
fn overdue_times_become_one_execution_when_the_pause_ends() {
    let (dir, store) = state();
    let folder = dir.path();
    let (_id, due) = saved_five(&store, folder, FRIDAY);

    // Devpit paused across four of the routine's dues: nothing leaves.
    for past in [due, due + 5 * MINUTE, due + 10 * MINUTE, due + 15 * MINUTE] {
        assert!(
            step(&store, folder, ZONE, true, past)
                .expect("step")
                .is_empty(),
            "a paused devpit delivers nothing, however much came due"
        );
    }
    assert!(
        routine_runs::read(&store, folder).of.is_empty(),
        "no execution was opened under the pause"
    );

    // The pause lifts: the dues that piled up are one execution, and the
    // clock that comes again while it waits hands the same one — no queue
    // grew behind it.
    let ones = step(&store, folder, ZONE, false, due + 20 * MINUTE).expect("step");
    assert_eq!(ones.len(), 1, "the piled-up dues are one execution");
    let again = step(&store, folder, ZONE, false, due + 25 * MINUTE).expect("step");
    assert_eq!(again.len(), 1);
    assert_eq!(
        again[0].pending.conversation, ones[0].pending.conversation,
        "still the one execution, not one per due that waited"
    );
    assert_eq!(again[0].pending.attempt, ones[0].pending.attempt);
}

#[test]
fn a_busy_or_failed_delivery_keeps_one_pending_execution_and_retries_it() {
    let (dir, store) = state();
    let folder = dir.path();
    let (id, due) = saved_five(&store, folder, FRIDAY);

    // Due: one letter, one execution.
    let ones = step(&store, folder, ZONE, false, due).expect("step");
    assert_eq!(ones.len(), 1);
    let first = &ones[0];

    // Busy: its own delivery still out. The clock that comes again is told
    // busy, nothing lands, nothing counts.
    let mut bus = session_bus::Bus::default();
    assert!(bus.claim(&first.pending.attempt), "one delivery at a time");
    assert!(
        !bus.claim(&first.pending.attempt),
        "a second delivery of one execution is busy: it waits"
    );
    bus.unclaim(&first.pending.attempt);

    // Failed: the letter never arrived — the pending stays as it was and
    // the failure counts.
    landed(&store, folder, ZONE, &id, None, due + MINUTE).expect("landed");
    let after = routine_runs::read(&store, folder);
    let one = after.of.get(&id).expect("the routine's run");
    assert_eq!(one.failures, 1, "a failed delivery counts");
    let kept = one.pending.as_ref().expect("the one execution still waits");
    assert_eq!(
        kept.attempt, first.pending.attempt,
        "the retry is the same turn"
    );
    assert_eq!(kept.conversation, first.pending.conversation);
    assert_eq!(
        next_at(&store, folder, &id),
        Some(due),
        "nothing was delivered: no due time moved"
    );

    // The retry: the next clock finds the same execution and hands it again.
    let again = step(&store, folder, ZONE, false, due + 5 * MINUTE).expect("step");
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].pending.attempt, first.pending.attempt);
    assert_eq!(again[0].pending.conversation, first.pending.conversation);
}

/// What the handoff's answer settles: only a letter that never left counts
/// its failure. A refusal — the routine the person paused, deleted, or
/// whose execution was replaced since the step — settles nothing, for the
/// state they left stands; a delivered or busy one is the turn's own end
/// to settle, not the hand's.
#[test]
fn a_refused_handoff_settles_nothing_while_a_failed_one_counts() {
    let settles = |result: RoutineDeliveryResult, expected: usize| {
        let mut calls = 0;
        after_handoff(result, || calls += 1);
        assert_eq!(
            calls, expected,
            "{result:?} called the settle {calls} time(s), not {expected}"
        );
    };
    settles(RoutineDeliveryResult::Delivered, 0);
    settles(RoutineDeliveryResult::Busy, 0);
    settles(RoutineDeliveryResult::Refused, 0);
    settles(RoutineDeliveryResult::Failed, 1);
}

#[test]
fn a_delivered_routine_turn_uses_its_fresh_conversation_and_restricted_origin() {
    let (dir, store) = state();
    let folder = dir.path();
    let (id, due) = saved_five(&store, folder, FRIDAY);

    // Due: one letter, its execution whole — a conversation of its own and
    // its own attempt.
    let ones = step(&store, folder, ZONE, false, due).expect("step");
    assert_eq!(ones.len(), 1);
    let one = &ones[0];

    // The turn that letter is delivered as: in its execution's own fresh
    // conversation — not the chat the person last opened — on the
    // orchestrator's account, and marked with the routine it runs, which is
    // the origin its tools are held to.
    let letter = letter("project_1", one);
    assert_eq!(letter.conversation, one.pending.conversation);
    assert_eq!(letter.execution, one.pending.attempt);
    assert_eq!(letter.routine, one.routine);
    let ask = routine_handoff::routine_ask(
        &letter,
        &fresh(&letter.conversation),
        Some("the-opener"),
        "/work/root",
    )
    .expect("a turn");
    assert_eq!(ask.conversation_id, one.pending.conversation);
    assert_eq!(
        ask.profile_id, "the-opener",
        "a fresh conversation spends the orchestrator's account"
    );
    assert_eq!(
        ask.from,
        Some(TurnFrom::Routine {
            id: one.routine.clone()
        }),
        "the routine's own origin, which holds the turn to its few tools"
    );

    // Delivered and answered: the run closes, the due time moves, and the
    // next execution opens a conversation of its own.
    landed(
        &store,
        folder,
        ZONE,
        &id,
        Some(&TurnEnd::default()),
        due + MINUTE,
    )
    .expect("landed");
    assert_eq!(
        next_at(&store, folder, &id),
        Some(due + 6 * MINUTE),
        "the delivered run moved the routine on"
    );
    let next = step(&store, folder, ZONE, false, due + 6 * MINUTE).expect("step");
    assert_eq!(next.len(), 1);
    assert_ne!(
        next[0].pending.conversation, one.pending.conversation,
        "each execution's conversation is its own"
    );
}

/// #5290 — the closing is one write of the orchestrator's settings: the
/// pending done, the run's conversation in the history and the routine's
/// next time land together or not at all, so a devpit that falls over
/// mid-closing cannot leave a closed run under a still-due routine — the
/// delivery that repeats after the restart. The settings row's own
/// revision is the write count.
#[test]
fn closing_a_run_writes_its_pending_and_next_time_in_one_write() {
    let (dir, store) = state();
    let folder = dir.path();
    let (id, due) = saved_five(&store, folder, FRIDAY);
    let ones = step(&store, folder, ZONE, false, due).expect("step");
    assert_eq!(ones.len(), 1, "the due routine's letter");

    // The settings row the closing writes, and its revision: one write
    // says one. This test's store holds nothing but this orchestrator's
    // settings, so the row is the one.
    let writes = |store: &Store| -> i64 {
        store
            .conn()
            .query_row("SELECT revision FROM preference", (), |row| row.get(0))
            .expect("the orchestrator's settings row")
    };
    let before = writes(&store);

    landed(
        &store,
        folder,
        ZONE,
        &id,
        Some(&TurnEnd::default()),
        due + MINUTE,
    )
    .expect("landed");

    assert_eq!(
        writes(&store) - before,
        1,
        "the closing writes the settings once: the run, the history and the next time land whole"
    );

    // And the one write carried every half of the closing.
    assert_eq!(
        next_at(&store, folder, &id),
        Some(due + 6 * MINUTE),
        "the next time moved"
    );
    let runs = routine_runs::read(&store, folder);
    assert!(runs.of[&id].pending.is_none(), "the pending is done");
    let history = crate::routine_history::read(&store, folder);
    assert_eq!(
        crate::routine_history::of(&history, &id).len(),
        1,
        "the delivered run's conversation is history"
    );
}

/// #5291 — the clock's look and its letters are one step under one hand: a
/// routine the person pauses or deletes lands before the step or after it,
/// never between its look and its letters — the gap the old clock read a
/// stale list through. The pause and the deletion here are the person's
/// real ones, and both orders of each are proved.
#[test]
fn the_clock_never_delivers_a_routine_paused_or_deleted_after_it_looked() {
    let (dir, store) = state();
    let folder = dir.path();
    let (id, due) = saved_five(&store, folder, FRIDAY);

    // The person's pause, then the step: what the step reads is what the
    // pause left — no letter, no execution, no due time moved.
    crate::schedules_boundary::routine_paused(&store, folder, &id, true, due).expect("paused");
    let ones = step(&store, folder, ZONE, false, due + MINUTE).expect("step");
    assert!(
        ones.iter().all(|one| one.routine != id),
        "no letter for a routine the pause reached first"
    );
    assert!(
        routine_runs::read(&store, folder).of.is_empty(),
        "no execution was opened for it"
    );
    assert_eq!(next_at(&store, folder, &id), Some(due));

    // The step, then the person's pause: both stand — the letter is out
    // with its execution whole on disk, and the pause lands on it, for the
    // pause came after the step's one read of everything.
    crate::schedules_boundary::routine_paused(&store, folder, &id, false, due + MINUTE)
        .expect("resumed");
    let ones = step(&store, folder, ZONE, false, due + 2 * MINUTE).expect("step");
    assert_eq!(ones.len(), 1, "the step, reading before the pause");
    let attempt = ones[0].pending.attempt.clone();
    crate::schedules_boundary::routine_paused(&store, folder, &id, true, due + 2 * MINUTE)
        .expect("paused");
    let after = routine_runs::read(&store, folder);
    assert_eq!(
        after.of[&id]
            .pending
            .as_ref()
            .expect("the step's execution")
            .attempt,
        attempt,
        "the pause wrote over nothing of the step's"
    );
    assert!(
        crate::schedules_boundary::routines(&store, folder)
            .iter()
            .find(|kept| kept.id == id)
            .expect("the routine")
            .paused,
        "the pause stands"
    );

    // The person's deletion, then the step: nothing is handed for a
    // routine that is gone, and nothing of it is left.
    let (gone, gone_due) = saved_five(&store, folder, FRIDAY);
    crate::schedules_boundary::routine_deleted(&store, folder, &gone).expect("gone");
    let ones = step(&store, folder, ZONE, false, gone_due).expect("step");
    assert!(
        ones.iter().all(|one| one.routine != gone),
        "no letter for a deleted routine"
    );
    assert!(
        !routine_runs::read(&store, folder).of.contains_key(&gone),
        "and no run of it is left"
    );
}
