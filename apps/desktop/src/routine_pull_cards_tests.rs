use serde_json::{json, Value};

use super::*;

/// One claim posted to the agent API, as a routine's turn posts it: the
/// method the limits reserved, from a folder no project holds, since where
/// the turn runs cannot matter — the destination is the repository's.
fn claimed(params: Value) -> Value {
    let said = crate::agent_api::answer(
        None,
        &json!({
            "method": METHOD,
            "params": params,
            "cwd": "/",
            "turnOrigin": devpit_agentapi::origin::ROUTINE,
        })
        .to_string(),
    );
    let said: Value = serde_json::from_str(&said).expect("json");
    assert!(said.get("ok").is_some(), "the claim was refused: {said}");
    said["ok"].clone()
}

/// The refusal a claim earns, for the tests that pin what it says.
fn refused(params: Value) -> String {
    let said = crate::agent_api::answer(
        None,
        &json!({
            "method": METHOD,
            "params": params,
            "cwd": "/",
            "turnOrigin": devpit_agentapi::origin::ROUTINE,
        })
        .to_string(),
    );
    let said: Value = serde_json::from_str(&said).expect("json");
    said["error"].as_str().unwrap_or_default().to_owned()
}

/// A project with a git origin and its board, in the tests' home — and out
/// of it again when the test is done: the home persists between runs, and a
/// project left behind would meet its twin on the next one. Two projects of
/// one origin is a claim that can only refuse.
struct Seeded {
    _dir: tempfile::TempDir,
    project: String,
}

impl Seeded {
    fn new(origin: &str) -> Seeded {
        let store = crate::projects::store().expect("store");
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path()).expect("the folder");
        let project = store
            .add_project(dir.path(), Some(origin))
            .expect("project");
        store.ensure_board(&project).expect("board");
        Seeded { _dir: dir, project }
    }

    /// The board's column id, by name.
    fn column(&self, name: &str) -> String {
        crate::projects::store()
            .expect("store")
            .columns(&self.project)
            .expect("columns")
            .into_iter()
            .find(|column| column.name == name)
            .unwrap_or_else(|| panic!("no column called {name}"))
            .id
    }
}

impl Drop for Seeded {
    fn drop(&mut self) {
        if let Ok(store) = crate::projects::store() {
            let _ = store.erase_project(&self.project);
        }
    }
}

/// #5146 — the claim reaches the project whose git origin is the pull
/// request's repository, and no other: two projects, two repositories, each
/// claim landing on its own board alone.
#[test]
fn a_pull_request_claim_reaches_only_its_repositorys_project() {
    let alpha = Seeded::new("git@github.com:aronpc/alpha-1628.git");
    let beta = Seeded::new("https://github.com/mqxdev/beta-1628");

    for (repository, of) in [
        ("https://github.com/aronpc/alpha-1628", &alpha),
        ("git@github.com:mqxdev/beta-1628.git", &beta),
    ] {
        let said = claimed(json!({
            "repository": repository,
            "number": 7,
            "url": "https://github.com/the-origin/pull/7",
            "title": "Fix the login redirect",
        }));
        assert_eq!(said["claimed"], json!(true), "{repository}: {said}");
        let card = said["cardId"].as_str().expect("the card");
        let holds = crate::projects::store()
            .expect("store")
            .live_card_project(card)
            .expect("read");
        assert_eq!(
            holds.as_deref(),
            Some(of.project.as_str()),
            "{repository} reached another project's board"
        );
    }
    let store = crate::projects::store().expect("store");
    assert_eq!(store.cards(&alpha.project).expect("cards").len(), 1);
    assert_eq!(store.cards(&beta.project).expect("cards").len(), 1);
}

/// #5147 — the claim lands in the board's first column of waiting work that
/// runs no step: here the first backlog column runs a step, so entering it
/// would start work, and the claim takes the next backlog column — not the
/// first column on the board, and not the newest backlog either.
#[test]
fn a_pull_request_claim_lands_in_the_first_step_free_backlog_column() {
    let seeded = Seeded::new("git@github.com:aronpc/columns-1628.git");
    let store = crate::projects::store().expect("store");
    // "inbox" and "refine" read as backlog by their names; one more waits too.
    let todo = store
        .create_column_at_end(&seeded.project, "todo")
        .expect("column");
    let step = store
        .create_step(
            &seeded.project,
            "command",
            "tests",
            r#"{"command":"make"}"#,
            false,
        )
        .expect("step");
    store
        .set_column_step(&seeded.column("inbox"), Some(&step))
        .expect("the first backlog column runs a step");

    let said = claimed(json!({
        "repository": "github.com/aronpc/columns-1628",
        "number": 3,
        "url": "https://github.com/aronpc/columns-1628/pull/3",
        "title": "Tidy the board",
    }));
    let refine = seeded.column("refine");
    assert_eq!(said["column"], json!(refine), "the claim: {said}");
    let cards = store.cards(&seeded.project).expect("cards");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].id, said["cardId"]);
    assert_eq!(cards[0].column_id, refine);
    assert_ne!(cards[0].column_id, todo);
}

/// #5148 — a destination sent along is not a filter: the claim is posted
/// with another project named and a column of its own board named, and
/// lands where the repository says — the project its origin belongs to, in
/// the first column of waiting work that runs no step.
#[test]
fn a_pull_request_claim_ignores_any_caller_supplied_destination() {
    let elsewhere = Seeded::new("git@github.com:aronpc/elsewhere-1628.git");
    let home = Seeded::new("git@github.com:aronpc/home-1628.git");

    let said = claimed(json!({
        "repository": "https://github.com/aronpc/home-1628",
        "number": 11,
        "url": "https://github.com/aronpc/home-1628/pull/11",
        "title": "A pull request worth a card",
        "project": elsewhere.project,
        "columnId": home.column("review"),
        "column": "review",
    }));
    let inbox = home.column("inbox");
    assert_eq!(said["column"], json!(inbox), "the claim: {said}");
    let store = crate::projects::store().expect("store");
    assert_eq!(
        store.cards(&elsewhere.project).expect("cards").len(),
        0,
        "a named project took the card"
    );
    let cards = store.cards(&home.project).expect("cards");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].column_id, inbox);
}

/// #5149 — the same pull request is one card however often it is claimed
/// and by whatever spelling: HTTPS once, owner/name after, and two claims
/// at the same moment. One card each, its body holding the pull request's
/// URL, and the durable claim under it.
#[test]
fn claiming_the_same_pull_request_twice_returns_one_card_with_its_url() {
    let seeded = Seeded::new("git@github.com:mqxdev/once-1628.git");
    let ask = |repository: &str, number: i64| {
        claimed(json!({
            "repository": repository,
            "number": number,
            "url": format!("https://github.com/mqxdev/once-1628/pull/{number}"),
            "title": "One card, however claimed",
        }))
    };
    let first = ask("https://github.com/mqxdev/once-1628", 21);
    assert_eq!(first["claimed"], json!(true));
    assert_eq!(first["existing"], json!(false));

    // The owner/name spelling, hostless: the project's own origin supplies
    // the host, and the key is the same.
    let again = ask("mqxdev/once-1628", 21);
    assert_eq!(again["claimed"], json!(false), "a second card: {again}");
    assert_eq!(again["existing"], json!(true));
    assert_eq!(again["cardId"], first["cardId"]);

    // Simultaneous, another pull request: two turns claiming it at once,
    // released together. No panic inside a thread — its peer waits on the
    // barrier.
    let start = std::sync::Barrier::new(2);
    let sides = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            start.wait();
            ask("git@github.com:mqxdev/once-1628.git", 22)
        });
        let b = scope.spawn(|| {
            start.wait();
            ask("github.com/mqxdev/once-1628", 22)
        });
        [a.join().expect("side a"), b.join().expect("side b")]
    });
    for side in &sides {
        assert_eq!(
            side["cardId"], sides[0]["cardId"],
            "one pull request, two cards"
        );
        assert_ne!(
            side["cardId"], first["cardId"],
            "another pull request, the first's card"
        );
    }
    assert_eq!(
        sides
            .iter()
            .filter(|side| side["claimed"] == json!(true))
            .count(),
        1,
        "both or neither made the card"
    );
    let store = crate::projects::store().expect("store");
    let cards = store.cards(&seeded.project).expect("cards");
    assert_eq!(cards.len(), 2, "a pull request made a second card");
    for (number, card) in [
        (21, first["cardId"].clone()),
        (22, sides[0]["cardId"].clone()),
    ] {
        let (held, url) = store
            .pull_request_claim("github.com", "mqxdev/once-1628", number, &seeded.project)
            .expect("read")
            .unwrap_or_else(|| panic!("pull request {number} was not kept"));
        assert_eq!(held, card);
        assert_eq!(
            url,
            format!("https://github.com/mqxdev/once-1628/pull/{number}")
        );
        let body = cards
            .iter()
            .find(|one| one.id == held)
            .unwrap_or_else(|| panic!("pull request {number}'s card"))
            .body
            .clone();
        assert_eq!(
            body,
            format!("https://github.com/mqxdev/once-1628/pull/{number}")
        );
    }
}

/// #5296 — the claim takes any owner whose repository maps to a project:
/// whose repositories are worth a card is the routine's instruction to
/// say, not devpit's code. The destination stays derived — the
/// repository's own project, in the first column of waiting work that
/// runs no step — and a repository no project keeps is still refused.
#[test]
fn a_claim_takes_any_owner_whose_repository_maps_to_a_project() {
    let seeded = Seeded::new("git@github.com:newfold/wide-5296.git");

    let said = claimed(json!({
        "repository": "https://github.com/newfold/wide-5296",
        "number": 3,
        "url": "https://github.com/newfold/wide-5296/pull/3",
        "title": "Another owner's pull request",
    }));
    assert_eq!(said["claimed"], json!(true), "the claim: {said}");
    let store = crate::projects::store().expect("store");
    let cards = store.cards(&seeded.project).expect("cards");
    assert_eq!(cards.len(), 1, "any owner's pull request is a card");
    assert_eq!(cards[0].column_id, seeded.column("inbox"));

    // A repository no project keeps is still refused: the destination is
    // not the caller's to pick, and not devpit's to guess.
    let none = refused(json!({
        "repository": "https://github.com/anyone/unmapped-5296",
        "number": 4,
        "url": "https://github.com/anyone/unmapped-5296/pull/4",
        "title": "No board to land on",
    }));
    assert!(
        none.contains("no devpit project has"),
        "the missing project: {none}"
    );
}

/// What a claim cannot decide alone, it refuses rather than guesses: a
/// repository no project keeps, one two projects keep, and a board with
/// no column of waiting work that runs no step.
#[test]
fn a_claim_that_cannot_decide_alone_is_refused_rather_than_guessed() {
    let none = refused(json!({
        "repository": "git@github.com:aronpc/kept-by-no-one-1628.git",
        "number": 2,
        "url": "https://github.com/aronpc/kept-by-no-one-1628/pull/2",
        "title": "No board to land on",
    }));
    assert!(
        none.contains("no devpit project has"),
        "the missing project: {none}"
    );

    // The same origin, two folders: a choice, which is not the claim's to
    // make.
    let one = Seeded::new("git@github.com:aronpc/two-ways-1628.git");
    let two = Seeded::new("git@github.com:aronpc/two-ways-1628.git");
    let both = refused(json!({
        "repository": "aronpc/two-ways-1628",
        "number": 4,
        "url": "https://github.com/aronpc/two-ways-1628/pull/4",
        "title": "Two boards, no choice",
    }));
    assert!(
        both.contains("refuses to choose"),
        "the closed failure: {both}"
    );
    drop((one, two));

    // Every column of waiting work runs a step: nowhere safe to land.
    let stepped = Seeded::new("git@github.com:aronpc/all-stepped-1628.git");
    let store = crate::projects::store().expect("store");
    let step = store
        .create_step(
            &stepped.project,
            "command",
            "tests",
            r#"{"command":"make"}"#,
            false,
        )
        .expect("step");
    for name in ["inbox", "refine"] {
        store
            .set_column_step(&stepped.column(name), Some(&step))
            .expect("a stepped column");
    }
    let nowhere = refused(json!({
        "repository": "git@github.com:aronpc/all-stepped-1628.git",
        "number": 5,
        "url": "https://github.com/aronpc/all-stepped-1628/pull/5",
        "title": "Nowhere safe",
    }));
    assert!(
        nowhere.contains("no column for waiting work that runs no step"),
        "the unsafe board: {nowhere}"
    );
}
