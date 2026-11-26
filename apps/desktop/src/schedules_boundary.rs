//! One hand on an orchestrator's routines. The list the person set is
//! rewritten by the window (a routine saved, paused or gone), by the clock
//! (a warning's time come, a proposal taken, the zone's offset moved) and
//! by a turn settling — and every one of those rewrites goes through here,
//! read and write under the same lock, so a change made while another held
//! the list is kept, not written over with what that one read before it.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use devpit_core::Store;
use devpit_rpc::{Kept, Routine, RpcError};
use serde_json::{json, Value};

use crate::routine_history::All;
use crate::routine_runs::Runs;
use crate::routine_schedule::{paused, saved};

/// Where the routines are kept, among an orchestrator's settings. Named
/// here and nowhere else: any other write of the array would be a second
/// writer no lock holds against the first.
const ROUTINES: &str = "routines";

/// The one hand, taken by every rewrite of the routines and by the clock's
/// opening of executions ([`crate::routine_delivery`]), so two writers that
/// each read the list before the other wrote cannot both land.
static CLOSING: Mutex<()> = Mutex::new(());

pub(crate) fn closing() -> MutexGuard<'static, ()> {
    CLOSING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The routines the person set, as they stand.
pub(crate) fn routines(store: &Store, folder: &Path) -> Vec<Kept> {
    store
        .orchestrator_settings(folder)
        .ok()
        .and_then(|all| serde_json::from_value(all[ROUTINES].clone()).ok())
        .unwrap_or_default()
}

/// The one write of the list, from under the hand only.
fn keep(store: &Store, folder: &Path, all: &[Kept]) -> Result<(), RpcError> {
    Ok(store.set_orchestrator_setting(folder, ROUTINES, json!(all))?)
}

/// Every rewrite of the routines goes through here: the list is read and
/// written with the hand held, so `how` sees what every rewrite before it
/// left, and what it leaves is not written over. A `how` that changes
/// nothing writes nothing. Nothing `how` calls may take the hand again —
/// no rewrite, no settle, no clock step — or the two wait on each other
/// forever. Answers what `how` answered, with the list as it left it.
pub(crate) fn rework<T>(
    store: &Store,
    folder: &Path,
    how: impl FnOnce(&mut Vec<Kept>) -> Result<T, RpcError>,
) -> Result<(T, Vec<Kept>), RpcError> {
    let _one = closing();
    let mut all = routines(store, folder);
    let before = all.clone();
    let done = how(&mut all)?;
    if all != before {
        keep(store, folder, &all)?;
    }
    Ok((done, all))
}

/// A routine the person saved, new or changed, kept whole: the one path
/// every save takes, under the hand, so a save landing while a turn
/// settles keeps both.
pub(crate) fn routine_saved(
    store: &Store,
    folder: &Path,
    id: Option<&str>,
    routine: Routine,
    now: i64,
) -> Result<String, RpcError> {
    rework(store, folder, |all| saved(all, id, routine, now)).map(|(kept, _)| kept)
}

/// A routine paused or resumed: the one path every pause takes.
pub(crate) fn routine_paused(
    store: &Store,
    folder: &Path,
    id: &str,
    pause: bool,
    now: i64,
) -> Result<(), RpcError> {
    rework(store, folder, |all| paused(all, id, pause, now)).map(|_| ())
}

/// A routine gone: the one path every deletion takes. The run it held
/// goes with it, in the same write — an orphan run is never a delivery
/// again, and it would hold a slot of the day for good.
pub(crate) fn routine_deleted(store: &Store, folder: &Path, id: &str) -> Result<(), RpcError> {
    rework_kept(store, folder, |all, runs, _history| {
        all.retain(|one| one.id != id);
        runs.of.remove(id);
        Ok(())
    })
    .map(|_| ())
}

/// Every step that settles the routines and what they keep — the runs,
/// the history — goes through here: the three are read under the one
/// hand together, `how` settles them as one step, and everything it
/// changed lands in one write, so a fall between writes cannot leave
/// half a step behind — a run closed while its routine is still due, the
/// delivery that repeats after the restart. A `how` that changes nothing
/// writes nothing. Nothing `how` calls may take the hand again — no
/// rewrite, no settle, no clock step — or the two wait on each other
/// forever. Answers what `how` answered, with the list as it left it.
pub(crate) fn rework_kept<T>(
    store: &Store,
    folder: &Path,
    how: impl FnOnce(&mut Vec<Kept>, &mut Runs, &mut All) -> Result<T, RpcError>,
) -> Result<(T, Vec<Kept>), RpcError> {
    let _one = closing();
    let mut all = routines(store, folder);
    let mut runs = crate::routine_runs::read(store, folder);
    let mut history = crate::routine_history::read(store, folder);
    let (before, runs_before, history_before) = (all.clone(), runs.clone(), history.clone());
    let done = how(&mut all, &mut runs, &mut history)?;
    let mut written: Vec<(&str, Value)> = Vec::new();
    if all != before {
        written.push((ROUTINES, json!(all)));
    }
    if runs != runs_before {
        written.push((crate::routine_runs::KEPT, json!(runs)));
    }
    if history != history_before {
        written.push((crate::routine_history::CONVERSATIONS, json!(history)));
    }
    if !written.is_empty() {
        store.set_orchestrator_settings(folder, &written)?;
    }
    Ok((done, all))
}

#[cfg(test)]
#[path = "schedules_boundary_tests.rs"]
mod tests;
