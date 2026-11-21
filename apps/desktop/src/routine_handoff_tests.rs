//! The handoff of a routine's letter, remembered on disk: a devpit that
//! falls over between the handoff and the turn's end never sends the same
//! prompt twice, and the run whose end was never heard counts once
//! against the day and not as a failure.

use devpit_core::Store;
use devpit_rpc::{Cadence, Kept, Routine};

use super::{marked, unheard, unmarked};
use crate::routine_delivery::{landed, letters};
use crate::routine_runs;
use crate::routine_schedule::saved;
use crate::session_bus::Bus;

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
fn every_five() -> Vec<Kept> {
    let mut all = Vec::new();
    saved(
        &mut all,
        None,
        Routine::Prompt {
            prompt: "Read the CI of every open pull request and tell me what fails.".to_owned(),
            cadence: Cadence::Interval { every_minutes: 5 },
        },
        FRIDAY,
    )
    .expect("saved");
    all
}

/// The routine kept on disk, as the clock's own step reads it back.
fn on_disk(store: &Store, folder: &std::path::Path) -> Vec<Kept> {
    let mut all = every_five();
    crate::schedules_boundary::rework(store, folder, |kept| {
        *kept = all.clone();
        Ok(())
    })
    .expect("kept");
    std::mem::take(&mut all)
}

/// #5183 — a letter already handed is not handed again after a restart.
/// The mark went on disk before the turn started, so a new Bus — memory
/// holding nothing of the old devpit — is refused off the disk, the run is
/// closed as one whose end was never heard, and the routine's next
/// delivery is a fresh execution.
#[test]
fn a_delivered_attempt_is_not_sent_again_after_a_restart() {
    let (dir, store) = state();
    let folder = dir.path();
    let all = on_disk(&store, folder);
    let id = all[0].id.clone();
    let due = all[0].next_at.expect("a next run");

    // The tick before the fall: one letter, its execution opened.
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, due).expect("read");
    assert_eq!(ones.len(), 1);
    let attempt = ones[0].pending.attempt.clone();

    // The handoff: the mark goes on disk before the turn starts — and then
    // devpit falls over, the turn's end never heard.
    marked(&store, folder, &id, &attempt).expect("marked");

    // A new Bus, as a restart finds it: memory holds nothing, and the
    // claim that kept one delivery at a time would pass again. The refusal
    // has to come from the disk.
    let mut bus = Bus::default();
    assert!(
        bus.claim(&attempt),
        "a new bus holds nothing of the old one"
    );
    bus.unclaim(&attempt);

    // The next tick: the same attempt is not handed again.
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, due + MINUTE).expect("read");
    assert!(ones.is_empty(), "the delivered attempt is not handed again");

    // The clock's first step after the fall closes the unheard run, and
    // the routine moves on to its next time.
    let all = unheard(&store, folder, ZONE, due + MINUTE, false);
    assert_eq!(all[0].next_at, Some(due + 6 * MINUTE), "the run moves on");
    let after = routine_runs::read(&store, folder);
    assert!(
        after.of[&id].pending.is_none(),
        "the unheard execution is closed, not waited on"
    );

    // The routine's next delivery is a fresh execution, not the same turn.
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(
        &store,
        folder,
        &all,
        &mut runs,
        ZONE,
        false,
        due + 6 * MINUTE,
    )
    .expect("read");
    assert_eq!(ones.len(), 1);
    assert_ne!(ones[0].pending.attempt, attempt, "a fresh execution");
}

/// #5184 — a run whose end was never heard is decided, not guessed at: it
/// counts once against the day's ceiling — a turn may have run — and as
/// neither failure nor success, the streak staying as it stood. On the
/// tick after the fall the delivered pending is closed, never resent.
#[test]
fn an_attempt_with_an_unknown_end_counts_once_against_the_day_and_not_as_a_failure() {
    let (dir, store) = state();
    let folder = dir.path();
    let all = on_disk(&store, folder);
    let id = all[0].id.clone();
    let due = all[0].next_at.expect("a next run");

    // One letter that never left: the failure counts, the same turn waits.
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, due).expect("read");
    let attempt = ones[0].pending.attempt.clone();
    landed(&store, folder, ZONE, &id, None, due + MINUTE).expect("landed");
    let after = routine_runs::read(&store, folder);
    assert_eq!(
        after.of[&id].failures, 1,
        "the letter that never left counts"
    );

    // The retry leaves — marked on disk before its turn — and devpit falls
    // over before the turn's end is heard: the end is unknown.
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(
        &store,
        folder,
        &all,
        &mut runs,
        ZONE,
        false,
        due + 2 * MINUTE,
    )
    .expect("read");
    assert_eq!(
        ones[0].pending.attempt, attempt,
        "the retry is the same turn"
    );
    marked(&store, folder, &id, &attempt).expect("marked");

    // The first tick after the fall closes it: the day counts one
    // delivered run, the streak of failures stays as it stood, and the
    // conversation the turn ran in is history.
    unheard(&store, folder, ZONE, due + 3 * MINUTE, false);
    let after = routine_runs::read(&store, folder);
    assert_eq!(after.day.count, 1, "the unknown end counts against the day");
    assert_eq!(after.of[&id].failures, 1, "an end unheard is no failure");
    assert!(after.of[&id].pending.is_none(), "closed, not resent");
    let history = crate::routine_history::read(&store, folder);
    assert_eq!(
        crate::routine_history::of(&history, &id).len(),
        1,
        "the delivered run's conversation is history"
    );

    // And once only: the tick after that changes nothing.
    unheard(&store, folder, ZONE, due + 4 * MINUTE, false);
    let after = routine_runs::read(&store, folder);
    assert_eq!(after.day.count, 1, "no second count of one run");
    assert_eq!(after.of[&id].failures, 1, "no failure made of it either");
}

/// A letter the chat refused — its conversation had a turn of its own —
/// gives the mark back and waits: nothing counts, and the next clock
/// hands the same attempt again, as it did before the mark existed.
#[test]
fn a_letter_the_chat_refused_keeps_the_same_turn_for_the_retry() {
    let (dir, store) = state();
    let folder = dir.path();
    let all = on_disk(&store, folder);
    let id = all[0].id.clone();
    let due = all[0].next_at.expect("a next run");

    // The handoff, then the chat's answer: another turn was already
    // running in that conversation, and this letter never began.
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, due).expect("read");
    let attempt = ones[0].pending.attempt.clone();
    marked(&store, folder, &id, &attempt).expect("marked");
    unmarked(&store, folder, &id, &attempt).expect("unmarked");

    // Nothing counted, nothing closed, and the next clock hands the same
    // attempt again.
    let after = routine_runs::read(&store, folder);
    assert_eq!(after.day.count, 0, "a refused letter counts nothing");
    assert_eq!(after.of[&id].failures, 0);
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, due + MINUTE).expect("read");
    assert_eq!(ones.len(), 1);
    assert_eq!(
        ones[0].pending.attempt, attempt,
        "the refused letter's retry is the same turn"
    );
}
