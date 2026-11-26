//! A routine's durable runs: the one pending execution, whole in the one
//! write a step holds; the day's ceiling over the orchestrator's summed
//! runs and held slots, in the cap's kept zone's day; and the failures in
//! a row that pause a routine.

use devpit_core::Store;
use devpit_rpc::{Cadence, Kept, Routine, TurnEnd, MOST_RUNS_A_DAY};

use super::{errored, opened, read, seen, succeeded, unhanded};
use crate::routine_delivery::{landed, step};
use crate::routine_history;
use crate::routine_schedule::saved;

/// Friday 2026-11-13, 00:00 UTC.
const FRIDAY: i64 = 1_794_528_000;
const MINUTE: i64 = 60;
const HOUR: i64 = 3_600;
/// The window's zone, as the window last said it.
const ZONE: (&str, i32) = ("America/Sao_Paulo", -180);
/// Nine hours ahead of the window's zone: at 20:00 UTC the two are a day
/// apart, São Paulo still in Friday and Tokyo already in Saturday.
const TOKYO: (&str, i32) = ("Asia/Tokyo", 540);

/// A store and its orchestrator's folder.
fn state() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("tmp");
    let store = Store::open(&dir.path().join("state.db")).expect("store");
    (dir, store)
}

/// The runs written through the one write a step holds, as the boundary
/// writes them.
fn written(store: &Store, folder: &std::path::Path, runs: super::Runs) {
    crate::schedules_boundary::rework_kept(store, folder, |_all, there, _history| {
        *there = runs;
        Ok(())
    })
    .expect("written");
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

/// One free prompt at a fixed time in a zone of its own, nine hours off
/// the window's: the day it counts in is not its zone's to turn.
fn tokyo_fixed() -> Vec<Kept> {
    let mut all = Vec::new();
    saved(
        &mut all,
        None,
        Routine::Prompt {
            prompt: "Read what the Tokyo morning CI left overnight.".to_owned(),
            cadence: Cadence::Fixed {
                minute: 9 * 60,
                days: Vec::new(),
                zone: "Asia/Tokyo".to_owned(),
                offset_minutes: 540,
            },
        },
        FRIDAY,
    )
    .expect("saved");
    all
}

#[test]
fn a_due_routine_keeps_one_pending_execution_whole_and_next_at_moves_only_after_delivery() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    let id = all[0].id.clone();
    let due = all[0].next_at.expect("a next run");

    // Due: one pending, whole — the conversation and the attempt a retry
    // takes — written through the one write, and read back off the disk.
    let mut runs = read(&store, folder);
    let pending = opened(&mut runs, &all[0], ZONE, due).expect("a pending");
    written(&store, folder, runs);
    let on_disk = read(&store, folder);
    let kept = on_disk.of[&id].pending.as_ref().expect("kept whole");
    assert_eq!(kept.attempt, pending.attempt);
    assert_eq!(kept.conversation, pending.conversation);
    assert_eq!(kept.due_at, due);
    assert_eq!(all[0].next_at, Some(due), "nothing was delivered yet");

    // Due again while it waits: the same pending — one execution, the
    // dues merged into it — and still nothing moved.
    let later = due + 5 * MINUTE;
    let mut runs = read(&store, folder);
    let again = opened(&mut runs, &all[0], ZONE, later).expect("the same pending");
    assert_eq!(
        again.conversation, pending.conversation,
        "a retry is the same turn"
    );
    assert_eq!(again.attempt, pending.attempt);
    let merged = runs.of[&id].pending.clone().expect("still one");
    assert_eq!(merged.due_at, due, "the earliest due is the one kept");
    assert_eq!(
        all[0].next_at,
        Some(due),
        "only a delivered prompt moves it"
    );

    // Delivered: the pending is done and next_at moves.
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
        opened(&mut runs, &all[0], ZONE, within).expect("a pending");
        succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    }
    opened(&mut runs, &all[1], ZONE, within).expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[1], ZONE, within);

    // The day is full — 287 of the runs the first routine's own — and
    // nothing more is delivered, by either routine.
    assert!(
        opened(&mut runs, &all[0], ZONE, within).is_none(),
        "the ceiling counts the orchestrator's routines summed"
    );
    assert!(opened(&mut runs, &all[1], ZONE, within).is_none());

    // What was kept says stopped, for the screen to read.
    written(&store, folder, runs.clone());
    let shown = seen(&read(&store, folder), &history, &all[0], ZONE, within);
    assert_eq!(shown.today, MOST_RUNS_A_DAY);
    assert!(shown.capped, "the stop is read off the kept state");

    // Saturday 01:00 UTC is still Friday 22:00 in São Paulo: the zone's
    // day has not turned, and a UTC day would have.
    let before_day = FRIDAY + 25 * HOUR;
    assert!(
        opened(&mut runs, &all[0], ZONE, before_day).is_none(),
        "the day turns in the routine's zone, not UTC's"
    );

    // Midnight in São Paulo: the day counts from zero and the routine runs.
    let next_day = FRIDAY + 27 * HOUR;
    opened(&mut runs, &all[0], ZONE, next_day).expect("the next day's run");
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
    opened(&mut runs, &all[0], ZONE, due).expect("a pending");
    unhanded(&mut runs, &mut all[0]);
    unhanded(&mut runs, &mut all[0]);
    assert!(!all[0].paused, "two failed runs run again");
    assert_eq!(runs.of[&id].failures, 2);
    assert!(runs.of[&id].pending.is_some(), "the retry is the same turn");

    // The retry arrived and answered: the failures reset.
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, due + MINUTE);
    assert_eq!(runs.of[&id].failures, 0);

    // Three in a row — two that never arrived, one that errored — pause.
    opened(&mut runs, &all[0], ZONE, due + 5 * MINUTE).expect("a pending");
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
    opened(&mut runs, &all[0], ZONE, resumed).expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, resumed);
    assert!(!all[0].paused);
    assert_eq!(runs.of[&id].failures, 0);
}

#[test]
fn two_due_routines_cannot_both_take_the_last_slot_of_the_day() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    all.append(&mut every_five());
    all.append(&mut every_five());

    // One slot left in the day: 287 delivered of the 288 there are.
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);
    let within = FRIDAY + 12 * HOUR;
    for _ in 0..MOST_RUNS_A_DAY - 1 {
        opened(&mut runs, &all[0], ZONE, within).expect("a pending");
        succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    }
    assert_eq!(runs.day.count, MOST_RUNS_A_DAY - 1);
    let (filled, filled_runs) = (all.clone(), runs.clone());
    crate::schedules_boundary::rework_kept(&store, folder, |all, runs, _history| {
        *all = filled;
        *runs = filled_runs;
        Ok(())
    })
    .expect("kept");

    // Two routines due in one tick: one letter takes the last slot, the
    // other holds — opening them both is how a day reaches 289.
    let ones = step(&store, folder, ZONE, false, within).expect("step");
    assert_eq!(ones.len(), 1, "one slot was left, and one routine took it");
    assert_eq!(ones[0].routine, all[1].id);

    // The delivered run closes onto the ceiling.
    landed(
        &store,
        folder,
        ZONE,
        &all[1].id,
        Some(&TurnEnd::default()),
        within,
    )
    .expect("landed");
    assert_eq!(
        read(&store, folder).day.count,
        MOST_RUNS_A_DAY,
        "the delivered run closed onto the ceiling"
    );

    // The held routine still waits: nothing more is delivered today.
    let again = step(&store, folder, ZONE, false, within).expect("step");
    assert!(again.is_empty(), "no 289th slot is taken");
    assert!(
        read(&store, folder)
            .of
            .get(&all[2].id)
            .is_none_or(|one| one.pending.is_none()),
        "the held routine opened nothing"
    );
}

#[test]
fn switching_between_zones_never_resets_the_days_count() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut interval = every_five();
    let mut fixed = tokyo_fixed();
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);
    let within = FRIDAY + 12 * HOUR;

    // Three delivered runs of the interval routine — the window's zone.
    for _ in 0..3 {
        opened(&mut runs, &interval[0], ZONE, within).expect("a pending");
        succeeded(&mut runs, &mut history, &mut interval[0], ZONE, within);
    }
    assert_eq!(runs.day.count, 3);

    // The fixed routine, timed in Tokyo, delivers: the same day counts
    // it — the ceiling is the orchestrator's, and its zone's day is not
    // the one that turns.
    opened(&mut runs, &fixed[0], ZONE, within).expect("a pending");
    succeeded(&mut runs, &mut history, &mut fixed[0], ZONE, within);
    assert_eq!(
        runs.day.count, 4,
        "a run timed in another zone counts on the same day"
    );

    // And back to the interval's: still the same day, still counting.
    opened(&mut runs, &interval[0], ZONE, within).expect("a pending");
    succeeded(&mut runs, &mut history, &mut interval[0], ZONE, within);
    assert_eq!(runs.day.count, 5, "switching back keeps the count");
}

/// #5295 — the first count keeps the zone it counted in, and the day is
/// that zone's from then on. A Runs from before zones were kept still
/// loads, carries none, and adopts the window's on the first read that
/// counts — and keeps that one from then on too.
#[test]
fn the_cap_day_is_the_zone_kept_the_first_time() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);
    let within = FRIDAY + 20 * HOUR;

    // The first count keeps the window's zone as the cap's own.
    opened(&mut runs, &all[0], ZONE, within).expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    assert_eq!(
        runs.day.zone,
        Some(super::CapZone {
            zone: ZONE.0.to_owned(),
            offset_minutes: ZONE.1,
        }),
        "the first count keeps the zone it counted in"
    );

    // A Runs from before zones were kept: it still loads, and has none.
    let old = serde_json::json!({
        "day": { "day": runs.day.day, "count": 2 },
        "of": {},
    });
    let mut runs = serde_json::from_value::<super::Runs>(old).expect("the old format still loads");
    assert_eq!(runs.day.zone, None, "the old format kept no zone");

    // Its first counting read adopts the window's zone and keeps it: the
    // old format never said which zone counted the day, so the day is the
    // window's from now — Tokyo's, one ahead of São Paulo's right now.
    opened(&mut runs, &all[0], TOKYO, within).expect("a pending");
    assert_eq!(
        runs.day.zone,
        Some(super::CapZone {
            zone: TOKYO.0.to_owned(),
            offset_minutes: TOKYO.1,
        }),
        "the first read after adopts the window's zone"
    );
    assert_eq!(runs.day.count, 0, "the day turned to the adopted zone's");
    succeeded(&mut runs, &mut history, &mut all[0], TOKYO, within);
    assert_eq!(runs.day.count, 1);

    // And from then on the window's zone is not the day's: back to São
    // Paulo, the day stays Tokyo's and the count carries on.
    opened(&mut runs, &all[0], ZONE, within).expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    assert_eq!(
        runs.day.count, 2,
        "the kept zone is the day's, not the window's"
    );
}

/// #5294 — the cap's day is counted in one zone, the one kept the first
/// time a run counted: at the same instant, a window that says São Paulo
/// and a window that says Tokyo — where the two are already a day apart —
/// are one day to the cap, and neither starts the count over.
#[test]
fn switching_the_window_zone_never_restarts_the_daily_cap() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);
    // 20:00 UTC is Friday 17:00 in São Paulo and Saturday 05:00 in Tokyo.
    let within = FRIDAY + 20 * HOUR;

    for _ in 0..3 {
        opened(&mut runs, &all[0], ZONE, within).expect("a pending");
        succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    }
    assert_eq!(runs.day.count, 3);

    // The window says Tokyo, at the very same instant: the count carries
    // on — the cap's zone is the one it kept, not the window's now.
    opened(&mut runs, &all[0], TOKYO, within).expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[0], TOKYO, within);
    assert_eq!(
        runs.day.count, 4,
        "a window that moved zones does not start the count over"
    );

    // And back to São Paulo: still the same day, still counting.
    opened(&mut runs, &all[0], ZONE, within).expect("a pending");
    succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    assert_eq!(runs.day.count, 5, "switching back keeps the count");
}

#[test]
fn a_delivery_that_never_left_gives_its_slot_back() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    all.append(&mut every_five());
    all.append(&mut every_five());

    // One slot left in the day, taken by the second routine's execution.
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);
    let within = FRIDAY + 12 * HOUR;
    for _ in 0..MOST_RUNS_A_DAY - 1 {
        opened(&mut runs, &all[0], ZONE, within).expect("a pending");
        succeeded(&mut runs, &mut history, &mut all[0], ZONE, within);
    }
    let (filled, filled_runs) = (all.clone(), runs.clone());
    crate::schedules_boundary::rework_kept(&store, folder, |all, runs, _history| {
        *all = filled;
        *runs = filled_runs;
        Ok(())
    })
    .expect("kept");
    let ones = step(&store, folder, ZONE, false, within).expect("step");
    assert_eq!(ones.len(), 1, "the last slot");
    assert_eq!(ones[0].routine, all[1].id);
    let pending = ones[0].pending.clone();

    // The letter never left: no turn ran, and the slot goes back to the day.
    landed(&store, folder, ZONE, &all[1].id, None, within + MINUTE).expect("landed");
    let mut runs = read(&store, folder);
    let mut history = routine_history::read(&store, folder);

    // A third routine, due in the same day, takes the slot back — and
    // closes the day at the ceiling, not past it.
    opened(&mut runs, &all[2], ZONE, within + 2 * MINUTE).expect("the given-back slot");
    succeeded(
        &mut runs,
        &mut history,
        &mut all[2],
        ZONE,
        within + 2 * MINUTE,
    );
    assert_eq!(runs.day.count, MOST_RUNS_A_DAY);

    // The failed letter's retry waits for a slot: nothing more opens
    // today, and the pending it keeps is the same turn.
    assert!(
        opened(&mut runs, &all[1], ZONE, within + 3 * MINUTE).is_none(),
        "the retry waits for a slot of its own"
    );
    let kept = runs.of[&all[1].id]
        .pending
        .as_ref()
        .expect("the same turn waits");
    assert_eq!(kept.attempt, pending.attempt);
    assert_eq!(kept.conversation, pending.conversation);
}
