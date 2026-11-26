//! The one hand proved: a routine saved, paused or deleted while a turn
//! settles neither disappears nor drags the list back to what the settle
//! read, its pending run goes with its deletion, and the kept keys are
//! named nowhere but their homes and the boundary.

use std::path::{Path, PathBuf};

use devpit_core::Store;
use devpit_rpc::{Cadence, Routine, TurnEnd};

use crate::routine_delivery::landed;

use super::{routine_deleted, routine_paused, routine_saved};

/// Friday 2026-11-13, 00:00 UTC.
const FRIDAY: i64 = 1_794_528_000;
const MINUTE: i64 = 60;
/// The window's zone, as the window last said it.
const ZONE: (&str, i32) = ("America/Sao_Paulo", -180);

/// A store, and the path of its own file, for the connections the
/// interleavings open.
fn state() -> (tempfile::TempDir, Store, PathBuf) {
    let dir = tempfile::tempdir().expect("tmp");
    let db = dir.path().join("state.db");
    let store = Store::open(&db).expect("store");
    (dir, store, db)
}

/// A free prompt on an interval, as a person saves one.
fn every(minutes: u32) -> Routine {
    Routine::Prompt {
        prompt: format!("Read the CI of every open pull request, every {minutes} minutes."),
        cadence: Cadence::Interval {
            every_minutes: minutes,
        },
    }
}

/// Runs `what` from its own thread with its own connection, as the app's
/// writers run: a settle from the session bus, a save from the window.
fn elsewhere<T: Send + 'static>(
    db: &Path,
    folder: &Path,
    what: impl FnOnce(&Store, &Path) -> T + Send + 'static,
) -> std::thread::JoinHandle<T> {
    let (db, folder) = (db.to_path_buf(), folder.to_path_buf());
    std::thread::spawn(move || {
        let store = Store::open(&db).expect("store");
        what(&store, &folder)
    })
}

/// One due prompt routine with its execution opened, as the clock opens
/// one: the letter that is out while the person's change lands. Answers
/// its id and when it is due.
fn letter_out(store: &Store, folder: &Path) -> (String, i64) {
    let id = routine_saved(store, folder, None, every(5), FRIDAY).expect("saved");
    let all = super::routines(store, folder);
    let due = all
        .iter()
        .find(|kept| kept.id == id)
        .expect("the routine")
        .next_at
        .expect("a next run");
    let ones = crate::routine_delivery::step(store, folder, ZONE, false, due).expect("step");
    assert_eq!(ones.len(), 1, "the due routine's letter, and only it");
    (id, due)
}

#[test]
fn saving_a_routine_while_a_turn_settles_keeps_both() {
    let (dir, store, db) = state();
    let folder = dir.path();
    let (a, due) = letter_out(&store, folder);
    let settled_at = due + MINUTE;

    // Both in flight at once: the hand holds each one's step until it has
    // read, so neither writes over the other's change.
    let held = super::closing();
    let settling = {
        let (id, db, folder) = (a.clone(), db.clone(), folder.to_path_buf());
        elsewhere(&db, &folder, move |store, folder| {
            landed(
                store,
                folder,
                ZONE,
                &id,
                Some(&TurnEnd::default()),
                settled_at,
            )
        })
    };
    let saving = elsewhere(&db, folder, move |store, folder| {
        routine_saved(store, folder, None, every(7), settled_at)
    });
    drop(held);
    settling.join().expect("settled").expect("landed");
    let saved = saving.join().expect("saved").expect("kept");

    let after = super::routines(&store, folder);
    assert_eq!(
        after.len(),
        2,
        "the settled routine and the saved one both stay"
    );
    let one = after
        .iter()
        .find(|kept| kept.id == a)
        .expect("the settled one");
    assert_eq!(one.last_run, Some(settled_at), "the settle landed on it");
    assert_eq!(one.next_at, Some(settled_at + 5 * MINUTE), "it moved on");
    assert!(
        after.iter().any(|kept| kept.id == saved),
        "the saved routine is there, not written over"
    );

    // The same two racing, unprompted: whichever way the threads land, both
    // changes stand.
    for round in 0..30 {
        let at = settled_at + (round + 1) * 10 * MINUTE;
        let settling = {
            let (id, db, folder) = (a.clone(), db.clone(), folder.to_path_buf());
            elsewhere(&db, &folder, move |store, folder| {
                landed(store, folder, ZONE, &id, Some(&TurnEnd::default()), at)
            })
        };
        let added = routine_saved(&store, folder, None, every(5), at).expect("saved");
        settling.join().expect("settled").expect("landed");
        let after = super::routines(&store, folder);
        assert_eq!(after.len(), 3, "no save is lost to the settle");
        let one = after
            .iter()
            .find(|kept| kept.id == a)
            .expect("the settled one");
        assert_eq!(one.last_run, Some(at), "no settle is lost to the save");
        routine_deleted(&store, folder, &added).expect("gone");
        assert_eq!(super::routines(&store, folder).len(), 2, "back to two");
    }
}

#[test]
fn pausing_or_deleting_while_a_turn_settles_never_restores_stale_times() {
    let (dir, store, db) = state();
    let folder = dir.path();
    let (a, due) = letter_out(&store, folder);
    let settled_at = due + MINUTE;

    // Paused while its turn settles: the pause stands, and the settle's own
    // last run and next time stand — the list is not dragged back to what
    // either read before the other wrote.
    let held = super::closing();
    let settling = {
        let (id, db, folder) = (a.clone(), db.clone(), folder.to_path_buf());
        elsewhere(&db, &folder, move |store, folder| {
            landed(
                store,
                folder,
                ZONE,
                &id,
                Some(&TurnEnd::default()),
                settled_at,
            )
        })
    };
    let pausing = {
        let (id, db, folder) = (a.clone(), db.clone(), folder.to_path_buf());
        elsewhere(&db, &folder, move |store, folder| {
            routine_paused(store, folder, &id, true, settled_at)
        })
    };
    drop(held);
    settling.join().expect("settled").expect("landed");
    pausing.join().expect("paused").expect("kept");

    let after = super::routines(&store, folder);
    let one = after
        .iter()
        .find(|kept| kept.id == a)
        .expect("the paused one");
    assert!(one.paused, "the pause survives the settle");
    assert_eq!(
        one.last_run,
        Some(settled_at),
        "the settle's run is not undone"
    );
    assert_eq!(
        one.next_at,
        Some(settled_at + 5 * MINUTE),
        "the settle's next time is not undone"
    );

    // Deleted while its turn settles: what is gone stays gone — the settle
    // must not write its snapshot of the list back.
    let (b, b_due) = letter_out(&store, folder);
    let b_settled_at = b_due + MINUTE;
    let held = super::closing();
    let settling = {
        let (id, db, folder) = (b.clone(), db.clone(), folder.to_path_buf());
        elsewhere(&db, &folder, move |store, folder| {
            landed(
                store,
                folder,
                ZONE,
                &id,
                Some(&TurnEnd::default()),
                b_settled_at,
            )
        })
    };
    let deleting = {
        let (id, db, folder) = (b.clone(), db.clone(), folder.to_path_buf());
        elsewhere(&db, &folder, move |store, folder| {
            routine_deleted(store, folder, &id)
        })
    };
    drop(held);
    settling.join().expect("settled").expect("landed");
    deleting.join().expect("deleted").expect("kept");
    let after = super::routines(&store, folder);
    assert!(
        after.iter().all(|kept| kept.id != b),
        "a deleted routine is not written back by the settle"
    );
    assert_eq!(after.len(), 1, "only the paused one is left");

    // Racing, unprompted: a pause and a deletion against each settle, and
    // neither comes undone.
    for round in 0..12 {
        let at = b_settled_at + i64::from(round) * 10 * MINUTE + 10 * MINUTE;
        let one = routine_saved(&store, folder, None, every(5), at).expect("saved");
        let settling = {
            let (id, db, folder) = (a.clone(), db.clone(), folder.to_path_buf());
            elsewhere(&db, &folder, move |store, folder| {
                landed(store, folder, ZONE, &id, Some(&TurnEnd::default()), at)
            })
        };
        routine_paused(&store, folder, &one, true, at).expect("paused");
        settling.join().expect("settled").expect("landed");
        let read = super::routines(&store, folder);
        let kept = read
            .iter()
            .find(|kept| kept.id == one)
            .expect("the fresh one");
        assert!(kept.paused, "a pause is never undone by the settle");

        let two = routine_saved(&store, folder, None, every(5), at).expect("saved");
        let settling = {
            let (id, db, folder) = (a.clone(), db.clone(), folder.to_path_buf());
            elsewhere(&db, &folder, move |store, folder| {
                landed(
                    store,
                    folder,
                    ZONE,
                    &id,
                    Some(&TurnEnd::default()),
                    at + MINUTE,
                )
            })
        };
        routine_deleted(&store, folder, &two).expect("gone");
        settling.join().expect("settled").expect("landed");
        assert!(
            super::routines(&store, folder)
                .iter()
                .all(|kept| kept.id != two),
            "a deletion is never undone by the settle"
        );
    }
}

/// #5292 — deleting a routine drops the run it held, in the same write:
/// an orphan run is never a delivery again, but it would hold a slot of
/// the day for good.
#[test]
fn deleting_a_routine_drops_its_pending_run() {
    let (dir, store, _db) = state();
    let folder = dir.path();
    let (id, _due) = letter_out(&store, folder);

    routine_deleted(&store, folder, &id).expect("gone");

    let runs = crate::routine_runs::read(&store, folder);
    assert!(
        !runs.of.contains_key(&id),
        "the deleted routine's pending run goes with it"
    );
}

#[test]
fn every_write_of_the_routines_array_goes_through_one_boundary() {
    // The keys of the routines and what they keep are named by the
    // boundary and the modules that own them — and by the boundary's one
    // writer through those names, nothing else. The compiler does half
    // the guarding — the writes live behind the boundary — and this does
    // the other half: no other module spells a key, so no other module
    // can write its array outside the one hand. The kept state's keys are
    // searched by their path, for `KEPT` is a word other modules have
    // their own constants for, and the runs' own literal is a word the
    // whole shell spells — a card's field among others.
    let mut outside = Vec::new();
    let mut files = Vec::new();
    gather(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    for file in files {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if matches!(
            name.as_str(),
            "schedules_boundary.rs" | "schedules_boundary_tests.rs"
        ) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let words = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        let named = words.clone().any(|word| word == "ROUTINES")
            || text.contains("\"routines\"")
            || text.contains("routine_runs::KEPT")
            || text.contains("routine_history::CONVERSATIONS")
            || (!matches!(
                name.as_str(),
                "routine_history.rs" | "routine_history_tests.rs"
            ) && text.contains("\"conversations\""));
        if named {
            outside.push(name);
        }
    }
    assert!(
        outside.is_empty(),
        "a kept-state key is named outside the boundary and its home: {outside:?}"
    );
}

/// Every Rust file under `of`, whatever depth.
fn gather(of: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(of).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            gather(&path, files);
        } else if path.extension().is_some_and(|one| one == "rs") {
            files.push(path);
        }
    }
}
