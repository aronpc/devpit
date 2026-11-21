use super::*;
use std::path::Path;
use std::sync::Barrier;

/// A store with a project, its board, and the first lane's column.
fn seeded() -> (tempfile::TempDir, Store, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(&dir.path().join("state.db")).expect("open");
    let root = dir.path().join("project");
    std::fs::create_dir_all(&root).expect("create");
    let project = store.add_project(&root, None).expect("project");
    store.ensure_board(&project).expect("board");
    let column = store.columns(&project).expect("columns")[0].id.clone();
    (dir, store, project, column)
}

fn pr<'a>(host: &'a str, repository: &'a str, number: i64) -> PullRequest<'a> {
    PullRequest {
        host,
        repository,
        number,
        url: "https://github.com/owner/repo/pull/1",
    }
}

#[test]
fn a_pull_request_is_claimed_once_by_repository_and_number() {
    let (dir, store, project, column) = seeded();
    let first = store
        .claim_pull_request(
            &project,
            &column,
            "first",
            &pr("github.com", "owner/repo", 7),
        )
        .expect("claim");
    assert!(first.made, "the first claim made no card");

    // The same pull request again: the card that already holds it, and
    // nothing made.
    let again = store
        .claim_pull_request(
            &project,
            &column,
            "again",
            &pr("github.com", "owner/repo", 7),
        )
        .expect("claim");
    assert_eq!(again.card_id, first.card_id);
    assert!(!again.made, "the second claim made a second card");

    // Every part of the key is load-bearing. Another number:
    let other_number = store
        .claim_pull_request(&project, &column, "n", &pr("github.com", "owner/repo", 8))
        .expect("claim");
    assert!(other_number.made, "another number is this pull request");
    assert_ne!(other_number.card_id, first.card_id);
    // Another repository:
    let other_repository = store
        .claim_pull_request(&project, &column, "r", &pr("github.com", "other/repo", 7))
        .expect("claim");
    assert!(
        other_repository.made,
        "another repository is this pull request"
    );
    // Another host, same repository and number:
    let other_host = store
        .claim_pull_request(
            &project,
            &column,
            "h",
            &pr("ghe.example.com", "owner/repo", 7),
        )
        .expect("claim");
    assert!(other_host.made, "another host is this pull request");

    // Another project: the pull request is unclaimed there, and this
    // project's claim keeps pointing at this project's card.
    let second_root = dir.path().join("second");
    std::fs::create_dir_all(&second_root).expect("create");
    let second = store.add_project(&second_root, None).expect("project");
    store.ensure_board(&second).expect("board");
    let second_column = store.columns(&second).expect("columns")[0].id.clone();
    let other_project = store
        .claim_pull_request(
            &second,
            &second_column,
            "p",
            &pr("github.com", "owner/repo", 7),
        )
        .expect("claim");
    assert!(
        other_project.made,
        "a claim in another project returned this one's card"
    );
    assert_ne!(other_project.card_id, first.card_id);

    assert_eq!(store.cards(&project).expect("cards").len(), 4);
    assert_eq!(store.cards(&second).expect("cards").len(), 1);
}

/// Both sides claim the same pull requests, released together each round by
/// a barrier, each on a connection of its own.
///
/// No panic inside: a thread that died mid-loop would leave its peer waiting
/// on the barrier forever, and the test would hang instead of fail. Claims
/// come back as results and are unwrapped once both sides are done.
fn claim_rounds(
    path: &Path,
    project: &str,
    column: &str,
    rounds: usize,
    start: &Barrier,
) -> Vec<Result<PullClaim, StoreError>> {
    let store = Store::open(path).expect("open");
    (0..rounds)
        .map(|round| {
            start.wait();
            store.claim_pull_request(
                project,
                column,
                "a pull request",
                &PullRequest {
                    host: "github.com",
                    repository: "owner/repo",
                    number: 100 + round as i64,
                    url: "https://github.com/owner/repo/pull/100",
                },
            )
        })
        .collect()
}

#[test]
fn two_simultaneous_claims_create_one_card() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let root = dir.path().join("project");
    std::fs::create_dir_all(&root).expect("create");
    let (project, column) = {
        let store = Store::open(&path).expect("open");
        let project = store.add_project(&root, None).expect("project");
        store.ensure_board(&project).expect("board");
        let column = store.columns(&project).expect("columns")[0].id.clone();
        (project, column)
    };

    // Two connections claiming the same pull requests at the same moment,
    // round after round: whichever side lands first, each pull request ends
    // as one card.
    let rounds = 8;
    let start = Barrier::new(2);
    let sides = std::thread::scope(|scope| {
        let a = scope.spawn(|| claim_rounds(&path, &project, &column, rounds, &start));
        let b = scope.spawn(|| claim_rounds(&path, &project, &column, rounds, &start));
        [a.join().expect("side a"), b.join().expect("side b")]
    });

    for (a, b) in sides[0].iter().zip(&sides[1]) {
        let a = a.as_ref().expect("side a was refused its claim");
        let b = b.as_ref().expect("side b was refused its claim");
        assert_eq!(a.card_id, b.card_id, "one pull request made two cards");
        assert_ne!(a.made, b.made, "both or neither made the card");
    }
    let store = Store::open(&path).expect("open");
    assert_eq!(store.cards(&project).expect("cards").len(), rounds);
}

#[test]
fn a_claim_keeps_the_pull_request_url_with_its_card() {
    let (_dir, store, project, column) = seeded();
    let claim = store
        .claim_pull_request(
            &project,
            &column,
            "Fix the login redirect",
            &PullRequest {
                host: "github.com",
                repository: "aronpc/devpit",
                number: 53,
                url: "https://github.com/aronpc/devpit/pull/53",
            },
        )
        .expect("claim");

    // Read from the store, not from the answer the call gave: the URL is
    // kept with the card, to be answered long after the claim was made.
    let (card_id, url) = store
        .pull_request_claim("github.com", "aronpc/devpit", 53, &project)
        .expect("read")
        .expect("the claim was kept");
    assert_eq!(card_id, claim.card_id);
    assert_eq!(url, "https://github.com/aronpc/devpit/pull/53");
}

#[test]
fn the_pull_request_claim_migration_keeps_existing_cards_untouched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    let root = dir.path().join("project");
    std::fs::create_dir_all(&root).expect("create");

    // A board with a card on it, as it stood before the claim table existed.
    let (project, column, card) = {
        let store = Store::open(&path).expect("open");
        let project = store.add_project(&root, None).expect("project");
        store.ensure_board(&project).expect("board");
        let column = store.columns(&project).expect("columns")[0].id.clone();
        let card = store
            .create_card(
                &project,
                &column,
                "a card that was already there",
                "the body",
            )
            .expect("card");
        // Back to before 037: the claim table goes, and the version that
        // says it is there.
        store
            .conn()
            .execute_batch("DROP TABLE pull_request_claim; PRAGMA user_version = 36;")
            .expect("undo 037");
        (project, column, card)
    };

    // The upgrade for real: 037 applies over rows that exist.
    let store = Store::open(&path).expect("the upgrade");
    let read = store
        .card(&card)
        .expect("read")
        .expect("the card survived the upgrade");
    assert_eq!(read.title, "a card that was already there");
    assert_eq!(read.body, "the body");
    assert_eq!(
        store
            .pull_request_claim("github.com", "owner/repo", 1, &project)
            .expect("read"),
        None,
        "the migration made a claim"
    );
    // And the table the migration left is the table a claim uses.
    let claim = store
        .claim_pull_request(
            &project,
            &column,
            "after the upgrade",
            &pr("github.com", "owner/repo", 1),
        )
        .expect("claim");
    assert!(claim.made);
}
