//! A routine's durable run state: the one execution whose time came and
//! waits, the day's count against its ceiling, and what each ending does.
//! The clock decides when; this is what survives it.
//!
//! What a pending execution is, and what each ending does to it:
//!
//! | the turn            | the pending    | failures | the day |
//! |--------------------|----------------|----------|---------|
//! | runs (busy)        | waits          | waits    | waits   |
//! | never arrived      | stays, retried | counts   | —       |
//! | arrived, errored   | done           | counts   | counts  |
//! | arrived, answered  | done           | resets   | counts  |
//!
//! The pending is written whole — its due, its conversation, its attempt —
//! before the handoff, so a crash cannot deliver one turn twice: a retry
//! is the same turn in the same conversation, and only the next execution
//! opens another. `next_at` moves only once the prompt was delivered;
//! until then the routine stays due, and every due that comes while one
//! waits merges into it. The day counts every delivered run of the
//! orchestrator's routines in the delivering routine's zone, and at
//! [`MOST_RUNS_A_DAY`] nothing more is delivered until the zone's
//! tomorrow — a stop the kept state holds for the screen to read. Three
//! failed runs in a row pause the routine; a run that answers resets
//! them.

use std::collections::BTreeMap;
use std::path::Path;

use devpit_core::Store;
use devpit_rpc::{Cadence, Kept, Routine, RoutineRuns, RpcError, MOST_RUNS_A_DAY};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::routine_history::All;

/// Where the run state is kept, among an orchestrator's settings.
const KEPT: &str = "runs";

/// The failed runs in a row a routine forgives; past them it pauses.
pub(crate) const MOST_FAILED_RUNS: u32 = 3;

/// One execution whose time came and whose prompt was not delivered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Pending {
    /// When its time came: the earliest due still undelivered.
    pub due_at: i64,
    /// The conversation its turn runs in, made when it opened: a retry
    /// reuses it, the next execution opens another.
    pub conversation: String,
    /// The handoff's own id, on disk before the handoff: a turn already
    /// delivered is not delivered twice after a crash.
    pub attempt: String,
}

/// The orchestrator's day, in a routine's zone: every delivered run of
/// its routines, summed, held against the day's ceiling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Day {
    /// The zone the day was counted in, as the routine was timed in it.
    pub zone: String,
    /// The day, since the epoch, in that zone.
    pub day: i64,
    /// Delivered runs so far that day.
    pub count: u32,
}

/// One routine's run state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Run {
    /// The one execution not delivered; a second due merges into it.
    pub pending: Option<Pending>,
    /// Failed runs in a row, since the last that did not fail.
    pub failures: u32,
}

/// Every routine's run state and the day's count, for one orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Runs {
    pub day: Day,
    /// By routine id.
    pub of: BTreeMap<String, Run>,
}

pub(crate) fn read(store: &Store, folder: &Path) -> Runs {
    store
        .orchestrator_settings(folder)
        .ok()
        .and_then(|all| serde_json::from_value(all[KEPT].clone()).ok())
        .unwrap_or_default()
}

pub(crate) fn keep(store: &Store, folder: &Path, runs: &Runs) -> Result<(), RpcError> {
    Ok(store.set_orchestrator_setting(folder, KEPT, json!(runs))?)
}

/// The zone a routine's day is counted in: the one its time is set in —
/// an interval has none of its own, and counts in the window's.
fn zone_of(routine: &Routine, window: (&str, i32)) -> (String, i32) {
    match routine {
        Routine::Warning {
            zone,
            offset_minutes,
            ..
        }
        | Routine::Prompt {
            cadence:
                Cadence::Fixed {
                    zone,
                    offset_minutes,
                    ..
                },
            ..
        } => (zone.clone(), *offset_minutes),
        Routine::Prompt {
            cadence: Cadence::Interval { .. },
            ..
        } => (window.0.to_owned(), window.1),
    }
}

/// The day `at` is in a zone `offset_minutes` from UTC.
fn day_in(offset_minutes: i32, at: i64) -> i64 {
    (at + i64::from(offset_minutes) * 60).div_euclid(86_400)
}

/// The day turns for `runs` as the delivering routine is timed: a new
/// zone day starts the count over, which is the cap lifting.
fn turned(runs: &mut Runs, zone: (&str, i32), now: i64) {
    let day = day_in(zone.1, now);
    if runs.day.zone != zone.0 || runs.day.day != day {
        runs.day = Day {
            zone: zone.0.to_owned(),
            day,
            count: 0,
        };
    }
}

/// One routine's time came: its one durable pending — the conversation
/// and attempt a retry reuses, with every due that came while it waited
/// merged into it. The pending is on disk before this returns, ahead of
/// any handoff. None when the routine is paused or the orchestrator's
/// day, in this routine's zone, is at its ceiling: nothing more is
/// delivered until the zone's tomorrow, and what was kept says so.
// The clock hands the pending to the orchestrator's chat; until that
// handoff lands, only the tests call this.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn opened(
    store: &Store,
    folder: &Path,
    runs: &mut Runs,
    kept: &Kept,
    window: (&str, i32),
    now: i64,
) -> Result<Option<Pending>, RpcError> {
    if kept.paused {
        return Ok(None);
    }
    let zone = zone_of(&kept.routine, window);
    turned(runs, (&zone.0, zone.1), now);
    if runs.day.count >= MOST_RUNS_A_DAY {
        // Kept as it stands: the screen reads the stop off what is on disk.
        return Ok(None);
    }
    let one = runs.of.entry(kept.id.clone()).or_default();
    // A pending already there is the one execution: it keeps the earliest
    // due, and its conversation and attempt, for the retry.
    let pending = one.pending.clone().unwrap_or_else(|| Pending {
        due_at: now,
        conversation: ulid::Ulid::generate().to_string().to_lowercase(),
        attempt: ulid::Ulid::generate().to_string().to_lowercase(),
    });
    one.pending = Some(pending.clone());
    keep(store, folder, runs)?;
    Ok(Some(pending))
}

/// The handoff failed on the way: the pending stays as it is — the same
/// conversation, the same attempt, a retry is the same turn — and the
/// failure counts. The third in a row pauses the routine.
// The clock calls this when the chat the pending was handed to refused
// it; until that handoff lands, only the tests do.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn unhanded(runs: &mut Runs, kept: &mut Kept) {
    let Some(one) = runs.of.get_mut(&kept.id) else {
        return;
    };
    one.failures += 1;
    if one.failures >= MOST_FAILED_RUNS {
        // Paused, a routine holds nothing: what waited is dropped, and
        // resuming runs at the routine's next time from then.
        kept.paused = true;
        one.pending = None;
    }
}

/// The turn was delivered and errored: the pending is done, its
/// conversation goes to the routine's history, the day counts one
/// delivered run, the failure counts — the third in a row pauses — and
/// `next_at` moves: the prompt was delivered.
// The clock calls this when the turn it handed off came back in error;
// until that handoff lands, only the tests do.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn errored(
    runs: &mut Runs,
    history: &mut All,
    kept: &mut Kept,
    window: (&str, i32),
    now: i64,
) {
    closed(runs, history, kept, window, now, true);
}

/// The turn was delivered and answered: the pending is done, its
/// conversation goes to the history, the day counts one delivered run,
/// the failures reset and `next_at` moves.
// The clock calls this when the turn it handed off came back answered;
// until that handoff lands, only the tests do.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn succeeded(
    runs: &mut Runs,
    history: &mut All,
    kept: &mut Kept,
    window: (&str, i32),
    now: i64,
) {
    closed(runs, history, kept, window, now, false);
}

/// One delivered turn, whatever it answered: the pending is done and its
/// conversation is history, the day counts one delivered run in the
/// routine's zone, and `next_at` moves — the prompt was delivered.
/// `failed` says whether the streak of failed runs grew or reset.
fn closed(
    runs: &mut Runs,
    history: &mut All,
    kept: &mut Kept,
    window: (&str, i32),
    now: i64,
    failed: bool,
) {
    let zone = zone_of(&kept.routine, window);
    turned(runs, (&zone.0, zone.1), now);
    runs.day.count += 1;
    if let Some(one) = runs.of.get_mut(&kept.id) {
        if let Some(pending) = one.pending.take() {
            crate::routine_history::linked(history, &kept.id, &pending.conversation);
        }
        one.failures = if failed { one.failures + 1 } else { 0 };
        if one.failures >= MOST_FAILED_RUNS {
            kept.paused = true;
        }
    }
    kept.last_run = Some(now);
    kept.next_at = Some(crate::routine_schedule::next_run(&kept.routine, now));
}

/// How a routine's runs stand for the person: the pending execution that
/// waits, the failures in a row, the orchestrator's delivered runs today
/// against the day's ceiling in the routine's zone, and the conversations
/// its delivered runs became.
pub(crate) fn seen(
    runs: &Runs,
    history: &All,
    kept: &Kept,
    window: (&str, i32),
    now: i64,
) -> RoutineRuns {
    let zone = zone_of(&kept.routine, window);
    let counted = runs.day.zone == zone.0 && runs.day.day == day_in(zone.1, now);
    let one = runs.of.get(&kept.id);
    RoutineRuns {
        pending: one.is_some_and(|one| one.pending.is_some()),
        failures: one.map_or(0, |one| one.failures),
        today: if counted { runs.day.count } else { 0 },
        capped: counted && runs.day.count >= MOST_RUNS_A_DAY,
        conversations: crate::routine_history::of(history, &kept.id),
    }
}

#[cfg(test)]
#[path = "routine_runs_tests.rs"]
mod tests;
