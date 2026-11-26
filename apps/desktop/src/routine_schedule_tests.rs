//! A routine's rules: the two cadences and the least interval, the prompt's
//! ceiling, the list's size, the old notices' road to a free prompt, and that
//! resuming joins what was missed into one delivery.

use devpit_core::Store;
use devpit_rpc::{Cadence, Kept, Routine, RoutineKind, LEAST_INTERVAL_MINUTES};
use serde_json::json;

use super::{equivalent, next_run, paused, saved, MOST_PROMPT_CHARS, MOST_ROUTINES};

/// Friday 2026-11-13, 00:00 UTC.
const FRIDAY: i64 = 1_794_528_000;
const MINUTE: i64 = 60;
const HOUR: i64 = 3_600;

/// A free prompt on a cadence.
fn prompt(cadence: Cadence) -> Routine {
    Routine::Prompt {
        prompt: "Read the CI of every open pull request and tell me what fails.".to_owned(),
        cadence,
    }
}

/// 09:00 in São Paulo, 12:00 UTC, on `days`.
fn at_nine(days: Vec<u32>) -> Cadence {
    Cadence::Fixed {
        minute: 9 * 60,
        days,
        zone: "America/Sao_Paulo".to_owned(),
        offset_minutes: -180,
    }
}

/// The morning notice as the closed format kept it, at 09:00 São Paulo.
fn morning_notice(days: Vec<u32>) -> Routine {
    Routine::Warning {
        warning: RoutineKind::Morning,
        minute: 9 * 60,
        days,
        zone: "America/Sao_Paulo".to_owned(),
        offset_minutes: -180,
    }
}

#[test]
fn a_routine_accepts_a_fixed_time_or_an_interval_of_at_least_five_minutes() {
    let mut all = Vec::new();
    // Friday's 12:00 UTC run is still ahead at 11:00.
    saved(
        &mut all,
        None,
        prompt(at_nine(Vec::new())),
        FRIDAY + 11 * HOUR,
    )
    .expect("a time on days in a zone saves");
    assert_eq!(all[0].next_at, Some(FRIDAY + 12 * HOUR));
    saved(
        &mut all,
        None,
        prompt(Cadence::Interval { every_minutes: 30 }),
        FRIDAY,
    )
    .expect("an interval saves");
    assert_eq!(all[1].next_at, Some(FRIDAY + 30 * MINUTE));
    // Four minutes apart is refused; five, the least there is, is kept.
    let too_close = prompt(Cadence::Interval {
        every_minutes: LEAST_INTERVAL_MINUTES - 1,
    });
    assert!(
        saved(&mut all, None, too_close, FRIDAY).is_err(),
        "closer together than the least interval is refused at the save"
    );
    saved(
        &mut all,
        None,
        prompt(Cadence::Interval {
            every_minutes: LEAST_INTERVAL_MINUTES,
        }),
        FRIDAY,
    )
    .expect("the least interval itself is kept");
    // A day past Saturday is not a day.
    assert!(
        saved(&mut all, None, prompt(at_nine(vec![7])), FRIDAY).is_err(),
        "days past Saturday are refused at the save"
    );
}

#[test]
fn a_routine_prompt_stops_at_sixteen_thousand_characters() {
    let mut all = Vec::new();
    // `é` is two bytes: the ceiling counts characters, however written.
    let at_most = Routine::Prompt {
        prompt: "é".repeat(MOST_PROMPT_CHARS),
        cadence: at_nine(Vec::new()),
    };
    saved(&mut all, None, at_most, FRIDAY).expect("sixteen thousand characters fit");
    let past = Routine::Prompt {
        prompt: "é".repeat(MOST_PROMPT_CHARS + 1),
        cadence: at_nine(Vec::new()),
    };
    assert!(
        saved(&mut all, None, past, FRIDAY).is_err(),
        "one character past the ceiling is refused"
    );
}

#[test]
fn an_orchestrator_keeps_at_most_twenty_routines() {
    let mut all = Vec::new();
    for _ in 0..MOST_ROUTINES {
        saved(&mut all, None, prompt(at_nine(Vec::new())), FRIDAY).expect("saved");
    }
    let one_more = prompt(Cadence::Interval { every_minutes: 30 });
    assert!(
        saved(&mut all, None, one_more, FRIDAY).is_err(),
        "a new routine past twenty is refused"
    );
    // Changing one of the twenty still saves: the count did not move.
    let id = all[0].id.clone();
    saved(
        &mut all,
        Some(&id),
        prompt(Cadence::Interval { every_minutes: 30 }),
        FRIDAY,
    )
    .expect("changing one of the kept routines saves");
    assert_eq!(all.len(), MOST_ROUTINES);
}

#[test]
fn an_old_notice_routine_becomes_an_equivalent_prompt_routine() {
    // As the closed format wrote it, before free prompts.
    let kept: Kept = serde_json::from_value(json!({
        "id": "routine_01",
        "kind": "morning",
        "minute": 540,
        "days": [1, 2, 3, 4, 5],
        "zone": "America/Sao_Paulo",
        "offsetMinutes": -180,
        "paused": false
    }))
    .expect("the closed format still reads");
    let opened = equivalent(&kept.routine);
    let Routine::Prompt { prompt, cadence } = &opened else {
        panic!("an old notice opens as a free prompt");
    };
    assert!(!prompt.trim().is_empty(), "it asks what the notice told");
    assert_eq!(
        cadence,
        &Cadence::Fixed {
            minute: 540,
            days: vec![1, 2, 3, 4, 5],
            zone: "America/Sao_Paulo".to_owned(),
            offset_minutes: -180
        }
    );
    // The same times: Friday afternoon's next run is Monday's, either way.
    let monday = FRIDAY + 3 * 24 * HOUR + 12 * HOUR;
    assert_eq!(next_run(&opened, FRIDAY + 13 * HOUR), monday);
    assert_eq!(next_run(&kept.routine, FRIDAY + 13 * HOUR), monday);
    // Saved over its own id, it keeps the id and the times it had.
    let mut all = vec![kept];
    saved(&mut all, Some("routine_01"), opened, FRIDAY + 13 * HOUR)
        .expect("saved as a free prompt");
    assert_eq!(all[0].id, "routine_01");
    assert_eq!(all[0].next_at, Some(monday));
}

#[test]
fn a_routine_runs_at_its_time_in_its_zone_on_its_days() {
    // 09:00 in São Paulo is 12:00 UTC.
    let every_day = morning_notice(Vec::new());
    assert_eq!(next_run(&every_day, FRIDAY + 11 * HOUR), FRIDAY + 12 * HOUR);
    assert_eq!(
        next_run(&every_day, FRIDAY + 12 * HOUR),
        FRIDAY + 36 * HOUR,
        "not twice"
    );
    // On weekdays, Friday afternoon's next run is Monday morning.
    assert_eq!(
        next_run(&morning_notice(vec![1, 2, 3, 4, 5]), FRIDAY + 13 * HOUR),
        FRIDAY + 3 * 24 * HOUR + 12 * HOUR
    );
}

#[test]
fn a_routine_resumed_after_missed_times_delivers_once() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = Store::open(&dir.path().join("state.db")).expect("store");
    let folder = dir.path();
    let id = crate::schedules_boundary::routine_saved(
        &store,
        folder,
        None,
        prompt(Cadence::Interval { every_minutes: 5 }),
        FRIDAY + 12 * HOUR,
    )
    .expect("saved");
    // Next at 12:05, paused at 12:03, resumed at 12:30: five times came
    // and went under the pause.
    let due = FRIDAY + 12 * HOUR + 5 * MINUTE;
    crate::schedules_boundary::routine_paused(&store, folder, &id, true, due - 2 * MINUTE)
        .expect("paused");
    crate::schedules_boundary::routine_paused(&store, folder, &id, false, due + 25 * MINUTE)
        .expect("resumed");
    let ones = crate::routine_delivery::step(
        &store,
        folder,
        ("America/Sao_Paulo", -180),
        false,
        due + 25 * MINUTE,
    )
    .expect("step");
    assert_eq!(ones.len(), 1, "the missed times are one delivery");
    assert_eq!(
        crate::schedules_boundary::routines(&store, folder)[0].next_at,
        Some(due),
        "the cadence moves on only once that one is delivered"
    );
}

#[test]
fn a_routine_resumed_before_it_is_due_keeps_its_next_time() {
    let mut all = Vec::new();
    let id = saved(
        &mut all,
        None,
        prompt(Cadence::Interval { every_minutes: 5 }),
        FRIDAY + 12 * HOUR,
    )
    .expect("saved");
    let due = FRIDAY + 12 * HOUR + 5 * MINUTE;
    paused(&mut all, &id, true, due - 2 * MINUTE).expect("paused");
    assert!(all[0].paused);
    paused(&mut all, &id, false, due - MINUTE).expect("resumed");
    assert!(!all[0].paused);
    assert_eq!(
        all[0].next_at,
        Some(due),
        "resumed before it is due, the next time it had is the one that stands"
    );
}
