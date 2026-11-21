//! A routine's durable runs: the one pending execution, whole on disk
//! before any handoff; the day's ceiling over the orchestrator's summed
//! runs, in the routine's zone's day; and the failures in a row that
//! pause a routine.

use devpit_core::Store;
use devpit_rpc::{Cadence, Kept, Routine, MOST_RUNS_A_DAY};

use super::{errored, keep, opened, read, seen, succeeded, unhanded};
use crate::routine_history;
use crate::routine_schedule::saved;

/// Friday 2026-11-13, 00:00 UTC.
const FRIDAY: i64 = 1_794_528_000;
const MINUTE: i64 = 60;
const HOUR: i64 = 3_600;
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

#[test]
fn a_due_routine_keeps_one_durable_pending_execution_and_next_at_moves_only_after_delivery() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    let id = all[0].id.clone();
    let due = all[0].next_at.expect("a next run");

    // Due: one pending, whole on disk before any handoff — no outcome was
    // called, and a fresh read already names the conversation and the
    // attempt a retry would take.
    let pending = opened(
        &store,
        folder,
        &mut read(&store, folder),
        &all[0],
        ZONE,
        due,
    )
    .expect("opened")
    .expect("a pending");
    let on_disk = read(&store, folder);
    let kept = on_disk.of[&id].pending.as_ref().expect("kept whole");
    assert_eq!(kept.attempt, pending.attempt);
    assert_eq!(kept.conversation, pending.conversation);
    assert_eq!(kept.due_at, due);
    assert_eq!(all[0].next_at, Some(due), "nothing was delivered yet");

    // Due again while it waits: the same pending — one execution, the
    // dues merged into it — and still nothing moved.
    let later = due + 5 * MINUTE;
    let again = opened(
        &store,
        folder,
        &mut read(&store, folder),
        &all[0],
        ZONE,
        later,
    )
    .expect("opened")
    .expect("the same pending");
    assert_eq!(
        again.conversation, pending.conversation,
        "a retry is the same turn"
    );
    assert_eq!(again.attempt, pending.attempt);
    let merged = read(&store, folder).of[&id]
        .pending
        .clone()
        .expect("still one");
    assert_eq!(merged.due_at, due, "the earliest due is the one kept");
    assert_eq!(
        all[0].next_at,
        Some(due),
        "only a delivered prompt moves it"
    );

    // Delivered: the pending is done and next_at moves.
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, later);
    assert_eq!(runs.of[&id].pending, None);
    assert_eq!(all[0].next_at, Some(later + 5 * MINUTE));
}

#[test]
fn an_orchestrator_stops_at_288_runs_in_its_routine_zone_day_and_resumes_the_next_day() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    all.append(&mut every_five());
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);

    // One São Paulo day: 12:00 UTC is 09:00 there. The first routine
    // stops one run short of the ceiling; the second's first run is the
    // day's last.
    let within = FRIDAY + 12 * HOUR;
    for _ in 0..MOST_RUNS_A_DAY - 1 {
        opened(&store, folder, &mut runs, &all[0], ZONE, within)
            .expect("opened")
            .expect("a pending");
        succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    }
    opened(&store, folder, &mut runs, &all[1], ZONE, within)
        .expect("opened")
        .expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[1], ZONE, within);

    // The day is full — 287 of the runs the first routine's own — and
    // nothing more is delivered, by either routine.
    assert!(
        opened(&store, folder, &mut runs, &all[0], ZONE, within)
            .expect("opened")
            .is_none(),
        "the ceiling counts the orchestrator's routines summed"
    );
    assert!(opened(&store, folder, &mut runs, &all[1], ZONE, within)
        .expect("opened")
        .is_none());

    // What was kept says stopped, for the screen to read.
    keep(&store, folder, &runs).expect("kept");
    let shown = seen(&read(&store, folder), &history, &all[0], ZONE, within);
    assert_eq!(shown.today, MOST_RUNS_A_DAY);
    assert!(shown.capped, "the stop is read off the kept state");

    // Saturday 01:00 UTC is still Friday 22:00 in São Paulo: the zone's
    // day has not turned, and a UTC day would have.
    let before_day = FRIDAY + 25 * HOUR;
    assert!(
        opened(&store, folder, &mut runs, &all[0], ZONE, before_day)
            .expect("opened")
            .is_none(),
        "the day turns in the routine's zone, not UTC's"
    );

    // Midnight in São Paulo: the day counts from zero and the routine runs.
    let next_day = FRIDAY + 27 * HOUR;
    opened(&store, folder, &mut runs, &all[0], ZONE, next_day)
        .expect("opened")
        .expect("the next day's run");
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, next_day);
    assert_eq!(runs.day.count, 1, "the new day starts the count over");
}

#[test]
fn three_consecutive_failed_executions_pause_the_routine_and_a_success_resets_them() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    let id = all[0].id.clone();
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);
    let due = all[0].next_at.expect("a next run");

    // Two handoffs that never arrived: the pending stays for the retry.
    opened(&store, folder, &mut runs, &all[0], ZONE, due)
        .expect("opened")
        .expect("a pending");
    unhanded(&mut runs, &mut all[0]);
    unhanded(&mut runs, &mut all[0]);
    assert!(!all[0].paused, "two failed runs run again");
    assert_eq!(runs.of[&id].failures, 2);
    assert!(runs.of[&id].pending.is_some(), "the retry is the same turn");

    // The retry arrived and answered: the failures reset.
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, due + MINUTE);
    assert_eq!(runs.of[&id].failures, 0);

    // Three in a row — two that never arrived, one that errored — pause.
    opened(&store, folder, &mut runs, &all[0], ZONE, due + 5 * MINUTE)
        .expect("opened")
        .expect("a pending");
    unhanded(&mut runs, &mut all[0]);
    unhanded(&mut runs, &mut all[0]);
    errored(&mut runs, &mut history, &mut all[0], ZONE, due + 6 * MINUTE);
    assert!(
        all[0].paused,
        "three failed runs in a row pause the routine"
    );
    assert_eq!(runs.of[&id].failures, 3);

    // Resumed, a run that answers resets them.
    crate::routine_schedule::paused(&mut all, &id, false, due + 10 * MINUTE).expect("resumed");
    let resumed = all[0].next_at.expect("a next run");
    opened(&store, folder, &mut runs, &all[0], ZONE, resumed)
        .expect("opened")
        .expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, resumed);
    assert!(!all[0].paused);
    assert_eq!(runs.of[&id].failures, 0);
}
