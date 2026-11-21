//! The clock's hand to the session bus: a due routine's free prompt becomes
//! a letter of its own — never a notice, never queued behind another —
//! delivered as the routine's turn in the conversation its execution
//! opened.
//!
//! Pauses come before everything: devpit's own pause holds every letter
//! and moves no due time, and a paused routine holds its own, so what came
//! due under either is one execution when it lifts. A busy delivery waits
//! and counts nothing; a letter that never left keeps its pending, counts
//! a failure and gives its slot back; a turn that ran closes the run
//! where it landed — [`crate::routine_runs`] holds what each ending does.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use devpit_core::Store;
use devpit_rpc::{Kept, Routine, RpcError, TurnEnd};
use tauri::{AppHandle, Emitter};

use crate::routine_runs::{Pending, Runs};
use crate::session_bus::{self, RoutineDeliveryResult, RoutineLetter};

/// One write of the run state at a time: the clock opens executions here
/// while a delivered turn ends elsewhere, each over state read fresh under
/// this lock, so neither rolls the other back.
static CLOSING: Mutex<()> = Mutex::new(());

fn closing() -> MutexGuard<'static, ()> {
    CLOSING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One due routine's letter, ready for the bus: what it says, and the one
/// execution it runs as.
pub(crate) struct Delivery {
    /// The routine's id.
    pub routine: String,
    /// What the person wrote when they saved the routine.
    pub prompt: String,
    /// The execution's own conversation and attempt, on disk already.
    pub pending: Pending,
}

/// Every due free prompt of one orchestrator, each with its one durable
/// pending opened first. A paused devpit delivers nothing and moves no due
/// time; a paused routine holds its own.
pub(crate) fn letters(
    store: &Store,
    folder: &Path,
    all: &[Kept],
    runs: &mut Runs,
    window: (&str, i32),
    devpit_paused: bool,
    now: i64,
) -> Result<Vec<Delivery>, RpcError> {
    if devpit_paused {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for kept in all {
        let Routine::Prompt { prompt, .. } = &kept.routine else {
            continue;
        };
        if kept.paused || kept.next_at.is_none_or(|at| at > now) {
            continue;
        }
        // None is the day's ceiling: nothing more until the zone's tomorrow.
        let Some(pending) = crate::routine_runs::opened(store, folder, runs, kept, window, now)?
        else {
            continue;
        };
        out.push(Delivery {
            routine: kept.id.clone(),
            prompt: prompt.clone(),
            pending,
        });
    }
    Ok(out)
}

/// The letter `one` of `project` becomes for the bus.
pub(crate) fn letter(project: &str, one: &Delivery) -> RoutineLetter {
    RoutineLetter {
        project: project.to_owned(),
        execution: one.pending.attempt.clone(),
        conversation: one.pending.conversation.clone(),
        routine: one.routine.clone(),
        prompt: one.prompt.clone(),
    }
}

/// The clock's step for one orchestrator: every due free prompt handed to
/// the session bus, each as its execution's own turn.
pub(crate) fn clock(
    app: &AppHandle,
    store: &Store,
    folder: &Path,
    project: &str,
    all: &[Kept],
    window: (&str, i32),
    now: i64,
) {
    let ones = {
        let _one = closing();
        let mut runs = crate::routine_runs::read(store, folder);
        letters(
            store,
            folder,
            all,
            &mut runs,
            window,
            crate::pausing::paused(),
            now,
        )
        .unwrap_or_default()
    };
    for one in ones {
        deliver(app, folder, project, window, &one);
    }
}

/// What closes a delivered run once its end is known: held by the handoff,
/// and by the failure told at the hand itself.
#[derive(Clone)]
struct Closing {
    app: AppHandle,
    folder: PathBuf,
    project: String,
    zone: String,
    offset: i32,
    id: String,
}

impl Closing {
    fn settled(&self, came: Option<&TurnEnd>) {
        settled_of(
            &self.app,
            &self.folder,
            &self.project,
            (self.zone.as_str(), self.offset),
            &self.id,
            came,
        );
    }
}

/// Hands one due routine's letter to the session bus. A letter that never
/// left lands here and now; one that is out lands when its turn ends.
fn deliver(app: &AppHandle, folder: &Path, project: &str, window: (&str, i32), one: &Delivery) {
    let closing = Closing {
        app: app.clone(),
        folder: folder.to_path_buf(),
        project: project.to_owned(),
        zone: window.0.to_owned(),
        offset: window.1,
        id: one.routine.clone(),
    };
    let hand = closing.clone();
    match session_bus::deliver_routine(letter(project, one), move |came| hand.settled(came)) {
        RoutineDeliveryResult::Delivered | RoutineDeliveryResult::Busy => {}
        RoutineDeliveryResult::Failed => closing.settled(None),
    }
}

/// What a delivery's end settles, and the screen told of it.
fn settled_of(
    app: &AppHandle,
    folder: &Path,
    project: &str,
    window: (&str, i32),
    id: &str,
    came: Option<&TurnEnd>,
) {
    let Ok(store) = Store::open_default() else {
        return;
    };
    if landed(&store, folder, window, id, came, now()).is_ok() {
        let _ = app.emit(crate::schedules::CHANGED, project);
    }
}

/// How a delivered run closes, as the kept state takes it: the turn's end —
/// errored or answered — or nothing, for a letter that never arrived, whose
/// pending stays for the retry and whose failure counts. A routine gone
/// while its turn ran closes with it. Everything it settled is kept whole
/// on disk.
pub(crate) fn landed(
    store: &Store,
    folder: &Path,
    window: (&str, i32),
    id: &str,
    came: Option<&TurnEnd>,
    now: i64,
) -> Result<(), RpcError> {
    let _one = closing();
    let mut runs = crate::routine_runs::read(store, folder);
    let mut history = crate::routine_history::read(store, folder);
    let mut all = crate::schedules::routines(store, folder);
    match all.iter_mut().find(|kept| kept.id == id) {
        Some(kept) => match came {
            Some(end) if end.is_error => {
                crate::routine_runs::errored(&mut runs, &mut history, kept, window, now)
            }
            Some(_) => crate::routine_runs::succeeded(&mut runs, &mut history, kept, window, now),
            None => crate::routine_runs::unhanded(&mut runs, kept),
        },
        None => {
            runs.of.remove(id);
        }
    }
    crate::routine_history::keep(store, folder, &history)?;
    crate::routine_runs::keep(store, folder, &runs)?;
    crate::schedules::keep_routines(store, folder, &all)?;
    Ok(())
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "routine_delivery_tests.rs"]
mod tests;
