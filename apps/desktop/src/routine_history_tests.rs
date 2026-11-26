//! The history: one conversation per delivered execution — a retried
//! handoff adds none, an error delivers all the same — oldest first, and
//! what the one write keeps reads back.

use devpit_core::Store;
use devpit_rpc::{Cadence, Kept, Routine};

use super::{of, read};
use crate::routine_runs;
use crate::routine_schedule::saved;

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

#[test]
fn each_delivered_execution_links_one_new_conversation_to_the_routine_history() {
    let (dir, store) = state();
    let folder = dir.path();
    let mut all = every_five();
    let id = all[0].id.clone();
    let mut runs = routine_runs::read(&store, folder);
    let mut history = read(&store, folder);
    let due = all[0].next_at.expect("a next run");

    // A handoff that failed twice delivers on the retry: the execution's
    // one conversation, and no other.
    let first = routine_runs::opened(&mut runs, &all[0], ZONE, due).expect("a pending");
    routine_runs::unhanded(&mut runs, &mut all[0]);
    routine_runs::unhanded(&mut runs, &mut all[0]);
    routine_runs::succeeded(&mut runs, &mut history, &mut all[0], ZONE, due + MINUTE);
    assert_eq!(of(&history, &id), vec![first.conversation.clone()]);

    // The next execution opens another conversation — an error delivers
    // too, and links the same one conversation.
    let second =
        routine_runs::opened(&mut runs, &all[0], ZONE, due + 5 * MINUTE).expect("a pending");
    assert_ne!(second.conversation, first.conversation);
    routine_runs::errored(&mut runs, &mut history, &mut all[0], ZONE, due + 6 * MINUTE);
    assert_eq!(
        of(&history, &id),
        vec![first.conversation.clone(), second.conversation.clone()],
        "oldest first, one per delivered execution"
    );

    // Another routine's conversations are its own.
    all.append(&mut every_five());
    assert!(of(&history, &all[1].id).is_empty());

    // And they last: what the one write keeps reads back.
    let kept = history;
    crate::schedules_boundary::rework_kept(&store, folder, |_all, _runs, history| {
        *history = kept;
        Ok(())
    })
    .expect("kept");
    assert_eq!(
        of(&read(&store, folder), &id),
        vec![first.conversation, second.conversation]
    );
}
