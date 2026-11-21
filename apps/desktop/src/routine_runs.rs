//! A routine's durable run state: the one execution whose time came and
//! waits, the day's count against its ceiling, and what each ending does.
//! The clock decides when; this is what survives it.
//!
//! What a pending execution is, and what each ending does to it:
//!
//! | the turn            | the pending    | failures | the day's slot |
//! |--------------------|----------------|----------|----------------|
//! | runs (busy)        | waits          | waits    | held           |
//! | never arrived      | stays, retried | counts   | given back     |
//! | arrived, errored   | done           | counts   | counted        |
//! | arrived, answered  | done           | resets   | counted        |
//! | out, end unheard   | done           | stays    | counted        |
//!
//! The pending is written whole — its due, its conversation, its attempt —
//! before the handoff, and marked out before its turn starts, so a crash
//! cannot deliver one turn twice: a retry is the same turn in the same
//! conversation, and only the next execution opens another. `next_at`
//! moves only once the prompt was delivered;
//! until then the routine stays due, and every due that comes while one
//! waits merges into it. The day is the orchestrator's own, in the
//! window's zone — whatever zone a routine is timed in, switching zones
//! is not a new day — and it counts every delivered run plus a held slot
//! for every execution opened and not yet settled: at
//! [`MOST_RUNS_A_DAY`] the day is full and nothing more is delivered
//! until tomorrow — a stop the kept state holds for the screen to read.
//! Three failed runs in a row pause the routine; a run that answers
//! resets them.

use std::collections::BTreeMap;
use std::path::Path;

use devpit_core::Store;
use devpit_rpc::{Kept, RoutineRuns, RpcError, MOST_RUNS_A_DAY};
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
    /// Whether the handoff reached the chat: marked on disk before the
    /// turn starts, so a devpit that comes back after a fall hands no
    /// second copy of the same prompt — it closes the run instead.
    pub delivered: bool,
    /// The day this execution's delivery holds a slot of, in the window's
    /// zone: taken when it opens, given back only by a handoff that never
    /// left, counted when the turn it delivered settles.
    pub slot: Option<i64>,
}

/// The orchestrator's day, in the window's zone: one day for every
/// routine of the orchestrator, whatever zone each is timed in — the
/// ceiling is the orchestrator's, and switching zones is not a new day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Day {
    /// The day, since the epoch, in the window's zone.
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

/// The day `at` is in a zone `offset_minutes` from UTC.
fn day_in(offset_minutes: i32, at: i64) -> i64 {
    (at + i64::from(offset_minutes) * 60).div_euclid(86_400)
}

/// The day turns for `runs` in the window's zone: a new day starts the
/// count over, which is the cap lifting. The zone a routine is timed in
/// does not turn it — the day is the orchestrator's, not the routine's.
fn turned(runs: &mut Runs, window: (&str, i32), now: i64) {
    let day = day_in(window.1, now);
    if runs.day.day != day {
        runs.day = Day { day, count: 0 };
    }
}

/// One routine's time came: its one durable pending — the conversation
/// and attempt a retry reuses, with every due that came while it waited
/// merged into it. The pending is on disk before this returns, ahead of
/// any handoff, holding one of the day's slots: the day's delivered runs
/// and held slots together stay under [`MOST_RUNS_A_DAY`], so two
/// routines due in one tick cannot both take the last. None when the
/// routine is paused or the day is full: nothing more is delivered until
/// tomorrow, and what was kept says so.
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
    turned(runs, window, now);
    let day = runs.day.day;
    // The slots the day holds: one for every execution opened and not
    // yet settled, waiting to deliver or already out. A handoff that
    // never left has given its slot back.
    let held = runs
        .of
        .values()
        .filter(|one| one.pending.as_ref().is_some_and(|p| p.slot == Some(day)))
        .count() as u32;
    // This routine's own execution may hold the slot already: a retry is
    // the same turn, and does not take a second one.
    let holds = runs
        .of
        .get(&kept.id)
        .and_then(|one| one.pending.as_ref())
        .is_some_and(|p| p.slot == Some(day));
    if !holds && runs.day.count + held >= MOST_RUNS_A_DAY {
        // Kept as it stands: the screen reads the stop off what is on disk.
        return Ok(None);
    }
    let one = runs.of.entry(kept.id.clone()).or_default();
    // A pending already there is the one execution: it keeps the earliest
    // due, and its conversation and attempt, for the retry — and holds
    // the day's slot, the one a handoff that never left gave back and it
    // takes again when it goes.
    let mut pending = one.pending.clone().unwrap_or_else(|| Pending {
        due_at: now,
        conversation: ulid::Ulid::generate().to_string().to_lowercase(),
        attempt: ulid::Ulid::generate().to_string().to_lowercase(),
        delivered: false,
        slot: None,
    });
    pending.slot = Some(day);
    one.pending = Some(pending.clone());
    keep(store, folder, runs)?;
    Ok(Some(pending))
}

/// The handoff failed on the way: the pending stays as it is — the same
/// conversation, the same attempt, a retry is the same turn — and the
/// failure counts. The letter never left, so the delivery mark comes off
/// with the slot it held, which goes back to the day, for whichever
/// routine runs next; the retry takes one when it goes. The third
/// failure in a row pauses the routine.
pub(crate) fn unhanded(runs: &mut Runs, kept: &mut Kept) {
    let Some(one) = runs.of.get_mut(&kept.id) else {
        return;
    };
    if let Some(pending) = one.pending.as_mut() {
        pending.slot = None;
        pending.delivered = false;
    }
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
pub(crate) fn errored(
    runs: &mut Runs,
    history: &mut All,
    kept: &mut Kept,
    window: (&str, i32),
    now: i64,
) {
    closed(runs, history, kept, window, now, Streak::Grew);
}

/// The turn was delivered and answered: the pending is done, its
/// conversation goes to the history, the day counts one delivered run,
/// the failures reset and `next_at` moves.
pub(crate) fn succeeded(
    runs: &mut Runs,
    history: &mut All,
    kept: &mut Kept,
    window: (&str, i32),
    now: i64,
) {
    closed(runs, history, kept, window, now, Streak::Reset);
}

/// What a run's ending does to the streak of failed runs.
enum Streak {
    /// One more failed run.
    Grew,
    /// Answered: the streak is over.
    Reset,
    /// End unheard: neither.
    Kept,
}

/// One delivered turn, whatever it answered: the pending is done and its
/// conversation is history, the day counts one delivered run, and
/// `next_at` moves — the prompt was delivered. `streak` says what the
/// ending did to the failed runs in a row.
fn closed(
    runs: &mut Runs,
    history: &mut All,
    kept: &mut Kept,
    window: (&str, i32),
    now: i64,
    streak: Streak,
) {
    turned(runs, window, now);
    runs.day.count += 1;
    if let Some(one) = runs.of.get_mut(&kept.id) {
        if let Some(pending) = one.pending.take() {
            crate::routine_history::linked(history, &kept.id, &pending.conversation);
        }
        match streak {
            Streak::Grew => one.failures += 1,
            Streak::Reset => one.failures = 0,
            Streak::Kept => {}
        }
        if one.failures >= MOST_FAILED_RUNS {
            kept.paused = true;
        }
    }
    kept.last_run = Some(now);
    kept.next_at = Some(crate::routine_schedule::next_run(&kept.routine, now));
}

/// The turn was handed to the chat and its end was never heard — devpit
/// fell over between the handoff and the ending. The run still closes:
/// the prompt was delivered, so the pending is done, its conversation is
/// history, the day counts one delivered run and `next_at` moves; the
/// streak of failed runs stays exactly as it stands, for an end unheard
/// is neither a failure nor a success.
pub(crate) fn unknown(
    runs: &mut Runs,
    history: &mut All,
    kept: &mut Kept,
    window: (&str, i32),
    now: i64,
) {
    closed(runs, history, kept, window, now, Streak::Kept);
}

/// How a routine's runs stand for the person: the pending execution that
/// waits, the failures in a row, the orchestrator's delivered runs today
/// against the day's ceiling, and the conversations its delivered runs
/// became.
pub(crate) fn seen(
    runs: &Runs,
    history: &All,
    kept: &Kept,
    window: (&str, i32),
    now: i64,
) -> RoutineRuns {
    let counted = runs.day.day == day_in(window.1, now);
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
