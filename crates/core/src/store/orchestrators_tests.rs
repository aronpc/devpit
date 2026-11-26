use std::sync::{Arc, Barrier};
use std::time::Duration;

use serde_json::json;

use super::*;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(&dir.path().join("state.db")).expect("open");
    (dir, store)
}

/// The point of the move: what the orchestrator writes in its own folder no
/// longer decides what it is linked to.
#[test]
fn a_settings_file_edited_after_it_was_brought_in_is_not_read() {
    let (dir, store) = store();
    let folder = dir.path().join("orchestrator").join("work");
    let file = folder.join(ORCHESTRATOR_SETTINGS);
    std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
    std::fs::write(&file, r#"{"profile":"claude","projects":["prj_a"]}"#).expect("write");

    let first = store.orchestrator_settings(&folder).expect("read");
    assert_eq!(first["projects"], json!(["prj_a"]));

    std::fs::write(
        &file,
        r#"{"profile":"other","projects":["prj_a","prj_secret"]}"#,
    )
    .expect("edited by the orchestrator");
    let after = store.orchestrator_settings(&folder).expect("read again");
    assert_eq!(after["projects"], json!(["prj_a"]));
    assert_eq!(after["profile"], json!("claude"));
}

#[test]
fn one_setting_changes_and_the_others_stay() {
    let (dir, store) = store();
    let folder = dir.path().join("work");
    store
        .set_orchestrator_setting(&folder, "profile", json!("claude"))
        .expect("account");
    store
        .set_orchestrator_setting(&folder, "projects", json!(["prj_a"]))
        .expect("links");
    let all = store.orchestrator_settings(&folder).expect("read");
    assert_eq!(all["profile"], json!("claude"));
    assert_eq!(all["projects"], json!(["prj_a"]));
}

/// Two connections writing different keys of the same settings, set to
/// interleave the way the desktop's outside-the-lock writers really do: both
/// read the old blob while a third connection holds the write lock, and both
/// are waiting to write when it lets go. Whichever writes last used to commit
/// what it read before the other's write — taking the other's key away.
#[test]
fn two_writers_of_different_settings_both_land() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let folder = dir.path().join("work");
    let holder = Store::open(&path).expect("open");
    holder
        .conn()
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock");

    let start = Arc::new(Barrier::new(2));
    let mut writers = Vec::new();
    for (store, key, value) in [
        (
            Store::open(&path).expect("open"),
            "runs",
            json!({"delivered": true}),
        ),
        (Store::open(&path).expect("open"), "heartbeat", json!(12)),
    ] {
        let start = Arc::clone(&start);
        let folder = folder.clone();
        writers.push(std::thread::spawn(move || {
            start.wait();
            store
                .set_orchestrator_setting(&folder, key, value)
                .expect("write");
        }));
    }
    // Long enough for both to have read and be waiting on the held lock.
    std::thread::sleep(Duration::from_millis(300));
    holder.conn().execute_batch("ROLLBACK").expect("unlock");
    for writer in writers {
        writer.join().expect("writer");
    }

    let all = holder.orchestrator_settings(&folder).expect("read");
    assert_eq!(all["runs"], json!({"delivered": true}));
    assert_eq!(all["heartbeat"], json!(12));
}

/// Several keys written together: when the write cannot happen, none of them
/// lands, and what was there before is left as it was.
#[test]
fn several_settings_land_together_or_not_at_all() {
    let (dir, store) = store();
    let folder = dir.path().join("work");
    store
        .set_orchestrator_setting(&folder, "seed", json!(1))
        .expect("seed");

    let holder = Store::open(&dir.path().join("state.db")).expect("open");
    holder
        .conn()
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock");
    store
        .conn()
        .busy_timeout(Duration::from_millis(50))
        .expect("timeout");
    let refused = store.set_orchestrator_settings(
        &folder,
        &[
            ("routines", json!([{"id": "r1"}])),
            ("runs", json!({"pending": true})),
            ("history", json!([])),
        ],
    );
    holder.conn().execute_batch("ROLLBACK").expect("unlock");
    assert!(refused.is_err(), "the write should have been refused");

    let after = store.orchestrator_settings(&folder).expect("read");
    assert_eq!(after["seed"], json!(1));
    for key in ["routines", "runs", "history"] {
        assert!(after[key].is_null(), "{key} landed without the others");
    }

    store
        .set_orchestrator_settings(
            &folder,
            &[
                ("routines", json!([{"id": "r1"}])),
                ("runs", json!({"pending": true})),
                ("history", json!([])),
            ],
        )
        .expect("write");
    let landed = store.orchestrator_settings(&folder).expect("read");
    assert_eq!(landed["seed"], json!(1));
    assert_eq!(landed["routines"], json!([{"id": "r1"}]));
    assert_eq!(landed["runs"], json!({"pending": true}));
    assert_eq!(landed["history"], json!([]));
}

/// The stamp is whole seconds, so a write in the same second as the last one
/// cannot show a move: wait out the boundary.
fn next_second() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock");
    let into = 1000 - u64::from(now.subsec_millis()) + 20;
    std::thread::sleep(Duration::from_millis(into));
}

#[test]
fn a_setting_write_still_moves_the_sync_stamp() {
    let (dir, store) = store();
    let folder = dir.path().join("work");
    store
        .set_orchestrator_setting(&folder, "profile", json!("claude"))
        .expect("write");
    let first = store
        .orchestrator_settings_at(&folder)
        .expect("stamped")
        .expect("a stamp");

    next_second();
    store
        .set_orchestrator_settings(&folder, &[("heartbeat", json!(12))])
        .expect("write");
    let second = store
        .orchestrator_settings_at(&folder)
        .expect("stamped")
        .expect("a stamp");
    assert!(
        second > first,
        "the second write did not move the stamp: {first} then {second}"
    );
}
