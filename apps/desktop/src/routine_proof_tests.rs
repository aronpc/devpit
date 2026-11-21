//! The Dependabot case, proved as one flow and off the network: the routine
//! the person set — daily at 01:30 in São Paulo, reading pull requests with
//! `gh` and claiming the security ones as cards — from the save to the
//! closed run.
//!
//! devpit's half is real throughout: the cadence and the due execution, the
//! letter, the turn's own conversation and origin, the gates on its shell
//! and its questions, the claim, the board it lands on, the run's closing.
//! The model's half is played from fixtures: [`FakeGh`] is the `gh` its
//! turn reads — no process runs, no network is reached — and
//! [`security_pull`] is its instruction read once, deterministically. The
//! predicate itself has no home in devpit's code: no label, no author and
//! no owner crosses the product — the person wrote those terms in the
//! routine's prompt ([`PROMPT`]) and the model reads them there. The tests
//! below say so where they check them.

use std::collections::BTreeMap;

use devpit_agentapi::origin::ROUTINE;
use devpit_core::Store;
use devpit_rpc::{Ask, Cadence, Conversation, Routine, TurnEnd, TurnFrom};
use serde_json::{json, Value};

use crate::routine_delivery::{landed, letter, letters};
use crate::routine_runs;
use crate::routine_schedule::saved;
use crate::session_bus;
use crate::session_bus::routine_handoff::{self, RoutineLetter};

/// Friday 2026-11-13, 00:00 UTC.
const FRIDAY: i64 = 1_794_528_000;
const MINUTE: i64 = 60;
const DAY: i64 = 86_400;
/// The window's zone, as the window last said it.
const ZONE: (&str, i32) = ("America/Sao_Paulo", -180);
/// 01:30 in São Paulo, as the clock counts it: 04:30 UTC.
const HALF_PAST_ONE: i64 = 90 * MINUTE - ZONE.1 as i64 * MINUTE;

/// What the person wrote once, when they saved the routine: the Dependabot
/// case's whole terms — whose repositories, which pull requests, read
/// afresh, claimed as cards, nothing merged, approved or closed.
const PROMPT: &str = "Scan the open pull requests of my repositories under \
     the owners aronpc and mqxdev, and no other owner's. A pull request is a \
     security one when it is open, its author is dependabot[bot], it comes \
     from no fork, and it carries the `security` label. Read them afresh \
     every time with gh pr list and gh pr view, and claim each security pull \
     request with devpit_claim_pull_request, and nothing else. Never merge, \
     never approve, never close: report what you found and leave the \
     decision to me.";

/// The routine as the person set it from Schedules: the Dependabot
/// instruction, daily at 01:30 in São Paulo.
fn dependabot() -> Routine {
    Routine::Prompt {
        prompt: PROMPT.to_owned(),
        cadence: Cadence::Fixed {
            minute: 90,
            days: Vec::new(),
            zone: ZONE.0.to_owned(),
            offset_minutes: ZONE.1,
        },
    }
}

/// A store and its orchestrator's folder, as the clock's own step keeps them.
fn state() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("tmp");
    let store = Store::open(&dir.path().join("state.db")).expect("store");
    (dir, store)
}

/// A conversation as the window hands one nobody spoke in: its id, and
/// nothing else — which is what a routine's execution opens.
fn fresh(id: &str) -> Conversation {
    Conversation {
        id: id.to_owned(),
        project_id: "project_1".to_owned(),
        card_id: None,
        card_title: None,
        card_on_board: false,
        profile: String::new(),
        model: None,
        permission: None,
        effort: None,
        cwd: None,
        session_id: None,
        messages: Vec::new(),
        older: false,
        cost_usd: 0.0,
        context: None,
        rewindable: Vec::new(),
        created_at: 0.0,
    }
}

/// A repository as devpit holds it: a project with this git origin and its
/// board, in the tests' home — and out of it again when the test ends, so
/// the home that persists between runs never meets two of one repository.
struct Repo {
    _dir: tempfile::TempDir,
    project: String,
    /// `owner/name`, the spelling two clones of one repository keep.
    repository: String,
}

impl Repo {
    fn new(owner: &str, name: &str) -> Repo {
        let store = crate::projects::store().expect("store");
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path()).expect("the folder");
        let project = store
            .add_project(
                dir.path(),
                Some(&format!("git@github.com:{owner}/{name}.git")),
            )
            .expect("project");
        store.ensure_board(&project).expect("board");
        Repo {
            _dir: dir,
            project,
            repository: format!("{owner}/{name}"),
        }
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

    /// The project's cards.
    fn cards(&self) -> Vec<devpit_core::store::CardRow> {
        crate::projects::store()
            .expect("store")
            .cards(&self.project)
            .expect("cards")
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        if let Ok(store) = crate::projects::store() {
            let _ = store.erase_project(&self.project);
        }
    }
}

/// One pull request as `gh` says it: everything the instruction's predicate
/// reads, plus the claim's own fields.
#[derive(Clone)]
struct Pr {
    number: i64,
    title: &'static str,
    /// `gh`'s own word: OPEN, CLOSED, MERGED.
    state: &'static str,
    author: &'static str,
    labels: Vec<&'static str>,
    /// The branch comes from another repository: a fork's pull request.
    cross_repository: bool,
}

impl Pr {
    /// A Dependabot pull request as Dependabot opens them: the shape the
    /// fixtures repeat, with `labels` and `state` to vary per case.
    fn dependabot(number: i64, labels: Vec<&'static str>, state: &'static str) -> Pr {
        Pr {
            number,
            title: "Bump the vulnerable dependency",
            state,
            author: "dependabot[bot]",
            labels,
            cross_repository: false,
        }
    }

    fn url(&self, repository: &str) -> String {
        format!("https://github.com/{repository}/pull/{}", self.number)
    }
}

/// The `gh` the routine's turn reads: one snapshot of every repository's
/// pull requests, canned, answering the two reads the turn's shell allows
/// and nothing else. No process runs and no network is reached; `reads` is
/// where "read them afresh every time" shows.
struct FakeGh {
    pulls: BTreeMap<String, Vec<Pr>>,
    /// Every read served: `owner/name` for a list, `owner/name#7` for a
    /// view. A turn that answered from memory would leave this empty.
    reads: Vec<String>,
}

impl FakeGh {
    /// One snapshot: what `gh pr list` would say in each repository today.
    fn new(snapshot: &[(&str, Vec<Pr>)]) -> FakeGh {
        FakeGh {
            pulls: snapshot
                .iter()
                .map(|(repository, pulls)| ((*repository).to_owned(), pulls.clone()))
                .collect(),
            reads: Vec::new(),
        }
    }

    /// `gh pr list --state open` in `repository`: its open pull requests,
    /// as this snapshot holds them.
    fn list(&mut self, repository: &str) -> Vec<Pr> {
        self.reads.push(repository.to_owned());
        self.pulls
            .get(repository)
            .map(|pulls| {
                pulls
                    .iter()
                    .filter(|pull| pull.state == "OPEN")
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `gh pr view <number>` in `repository`: one pull request as it stands
    /// in this snapshot — state and all, whatever the list said.
    fn view(&mut self, repository: &str, number: i64) -> Option<Pr> {
        self.reads.push(format!("{repository}#{number}"));
        self.pulls
            .get(repository)?
            .iter()
            .find(|pull| pull.number == number)
            .cloned()
    }
}

/// Whether `pull` of `repository` is a security pull request the routine's
/// turn claims. The predicate has no home in devpit's code — no label, no
/// author and no owner is read by the product — the person wrote it in the
/// routine's prompt and the model reads it there. This function is that
/// reading, pinned once, so the case is proved against fixtures and not
/// against a live model.
fn security_pull(pull: &Pr, repository: &str) -> bool {
    let owner = repository.split('/').next().unwrap_or_default();
    pull.state == "OPEN"
        && pull.author == "dependabot[bot]"
        && !pull.cross_repository
        && pull.labels.contains(&"security")
        && ["aronpc", "mqxdev"].contains(&owner)
}

/// One question posted to the agent API, as every process of the routine's
/// turn posts it: carrying the origin the turn's environment gave it.
fn asked(method: &str, params: Value) -> String {
    crate::agent_api::answer(
        None,
        &json!({
            "method": method,
            "params": params,
            "cwd": "/",
            "turnOrigin": ROUTINE,
        })
        .to_string(),
    )
}

/// A claim posted as the turn posts it: the one write the door allows.
fn claimed(params: Value) -> Result<Value, String> {
    let said = asked(crate::routine_pull_cards::METHOD, params);
    let said: Value = serde_json::from_str(&said).expect("json");
    match (said.get("ok"), said.get("error")) {
        (Some(ok), _) => Ok(ok.clone()),
        (None, Some(why)) => Err(why.as_str().unwrap_or_default().to_owned()),
        _ => panic!("neither ok nor error: {said}"),
    }
}

/// What one routine turn came to: the turn it ran as, the reads it served,
/// and the claims it made.
struct Ran {
    ask: Ask,
    read: Vec<String>,
    /// One claim: `repository`, `number`, and the claim's own answer.
    claimed: Vec<(String, i64, Value)>,
}

/// The routine's turn, run as its letter delivers it: the turn is built by
/// the bus and runs with the origin `with_origin` gives it, and every read
/// and every write it attempts passes the gates a real turn passes —
/// `allows` on the shell, the agent API's door on the questions. What is
/// played is the model's judgement: whose repositories its instruction
/// names, and which pull requests its predicate ([`security_pull`]) takes.
/// This stands where the CLI's agent sits; [`FakeGh`] is its whole world.
fn the_turn(note: &RoutineLetter, repos: &[&Repo], gh: &mut FakeGh) -> Ran {
    let ask = routine_handoff::routine_ask(
        note,
        &fresh(&note.conversation),
        Some("the-opener"),
        "/work/root",
    )
    .expect("a turn");
    let env = crate::routine_turn::with_origin(Vec::new(), ask.from.as_ref());
    assert!(
        !crate::routine_tools::for_origin(&env).is_empty(),
        "the turn runs with only its named tools"
    );
    let mut ran = Ran {
        ask,
        read: Vec::new(),
        claimed: Vec::new(),
    };
    for repo in repos {
        // "my repositories under the owners aronpc and mqxdev, and no other
        // owner's": the instruction names whose repositories are scanned.
        let owner = repo.repository.split('/').next().unwrap_or_default();
        if !["aronpc", "mqxdev"].contains(&owner) {
            continue;
        }
        let list = "gh pr list --state open \
             --json number,title,url,state,author,labels,isCrossRepository";
        assert!(
            crate::routine_tools::allows("Bash", &json!({ "command": list })),
            "the scan is one of the two reads the turn's shell allows"
        );
        for pull in gh.list(&repo.repository) {
            if !security_pull(&pull, &repo.repository) {
                continue;
            }
            // Read afresh before claiming: the list's word is not the view's.
            let view = format!(
                "gh pr view {} --json number,title,url,state,author,labels,isCrossRepository",
                pull.number
            );
            assert!(crate::routine_tools::allows(
                "Bash",
                &json!({ "command": view })
            ));
            let Some(stands) = gh.view(&repo.repository, pull.number) else {
                continue;
            };
            if !security_pull(&stands, &repo.repository) {
                continue;
            }
            let said = claimed(json!({
                "repository": repo.repository,
                "number": stands.number,
                "url": stands.url(&repo.repository),
                "title": stands.title,
            }))
            .expect("the claim");
            ran.claimed
                .push((repo.repository.clone(), stands.number, said));
        }
    }
    ran.read = gh.reads.clone();
    ran
}

/// The routine saved and kept, its first letter due at 01:30 in its zone.
/// Answers the routine's id.
fn set(store: &Store, folder: &std::path::Path) -> String {
    let mut all = Vec::new();
    let id = saved(&mut all, None, dependabot(), FRIDAY).expect("saved");
    crate::schedules_boundary::rework(store, folder, |kept| {
        *kept = all.clone();
        Ok(())
    })
    .expect("kept");
    assert_eq!(all[0].next_at, Some(FRIDAY + HALF_PAST_ONE));
    id
}

/// One due letter, read as the clock's step reads it.
fn due(store: &Store, folder: &std::path::Path, all: &[devpit_rpc::Kept], now: i64) -> usize {
    let mut runs = routine_runs::read(store, folder);
    letters(store, folder, all, &mut runs, ZONE, false, now)
        .expect("read")
        .len()
}

/// #5165 — the routine runs daily at 01:30 in São Paulo: saved from
/// Schedules, its first due is 01:30 in its zone — not 01:30 on the clock
/// the process reads — a minute before it nothing is due, and each answered
/// run sets the next for the zone's tomorrow, every day, none skipped.
#[test]
fn the_dependabot_routine_runs_daily_at_0130_in_sao_paulo() {
    let (dir, store) = state();
    let folder = dir.path();
    let id = set(&store, folder);
    // 01:30 in São Paulo is 04:30 UTC; 01:30 UTC would be 22:30 the day
    // before in the zone, which is not when the person asked to run.
    let first = FRIDAY + HALF_PAST_ONE;
    let mut all = crate::schedules_boundary::routines(&store, folder);
    assert_ne!(all[0].next_at, Some(FRIDAY + 90 * MINUTE));

    assert_eq!(due(&store, folder, &all, first - MINUTE), 0, "not due yet");
    assert_eq!(due(&store, folder, &all, first), 1, "due at 01:30");

    // Each answered run sets the next for the zone's tomorrow, and every
    // day runs: Friday's next is Saturday's 01:30, Saturday's Sunday's.
    for (at, tomorrow) in [(first, first + DAY), (first + DAY, first + 2 * DAY)] {
        landed(
            &store,
            folder,
            ZONE,
            &id,
            Some(&TurnEnd::default()),
            at + MINUTE,
        )
        .expect("landed");
        all = crate::schedules_boundary::routines(&store, folder);
        assert_eq!(
            all[0].next_at,
            Some(tomorrow),
            "the next run is the zone's tomorrow at 01:30"
        );
        assert_eq!(due(&store, folder, &all, tomorrow), 1);
    }
}

/// #5166 — the routine considers only open security pull requests from
/// aronpc's and mqxdev's repositories, with the `gh` its turn reads
/// simulated: a fork's pull request, a common Dependabot pull request
/// without the label, a forbidden owner's and a closed one are none of its
/// business, and only the two owners' repositories are scanned at all.
#[test]
fn the_dependabot_routine_considers_only_open_security_pulls_from_aronpc_and_mqxdev() {
    // The predicate's home: the person wrote its terms in the prompt —
    // devpit's code reads no label, no author, no owner — and the fixtures
    // below are those terms, one per negative.
    for term in ["aronpc and mqxdev", "dependabot[bot]", "`security`"] {
        assert!(PROMPT.contains(term), "the instruction names {term}");
    }

    let mine = Repo::new("aronpc", "dep-src-1633");
    let other = Repo::new("mqxdev", "lib-1633");
    let foreign = Repo::new("jholhewres", "foreign-1633");
    let client = Repo::new("pmac", "work-1633");
    let mut gh = FakeGh::new(&[
        (
            "aronpc/dep-src-1633",
            vec![
                // The one security pull request: open, Dependabot's, labeled.
                Pr::dependabot(41, vec!["security"], "OPEN"),
                // A common Dependabot pull request without the label.
                Pr::dependabot(42, Vec::new(), "OPEN"),
                // A fork's: the same security shape, another repository's branch.
                Pr {
                    cross_repository: true,
                    ..Pr::dependabot(77, vec!["security"], "OPEN")
                },
                // Closed: the list never says it, open is the predicate's first word.
                Pr::dependabot(78, vec!["security"], "CLOSED"),
            ],
        ),
        (
            "mqxdev/lib-1633",
            vec![Pr::dependabot(7, vec!["security"], "OPEN")],
        ),
        (
            "jholhewres/foreign-1633",
            vec![Pr::dependabot(9, vec!["security"], "OPEN")],
        ),
        (
            "pmac/work-1633",
            vec![Pr::dependabot(2, vec!["security"], "OPEN")],
        ),
    ]);

    let (dir, store) = state();
    let folder = dir.path();
    let id = set(&store, folder);
    let all = crate::schedules_boundary::routines(&store, folder);
    let first = FRIDAY + HALF_PAST_ONE;
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, first).expect("read");
    assert_eq!(ones.len(), 1);
    let ran = the_turn(
        &letter("project_1", &ones[0]),
        &[&mine, &other, &foreign, &client],
        &mut gh,
    );

    // Two claims, one per owner: the two open security Dependabot pull
    // requests, and nothing else.
    let seen: Vec<(String, i64)> = ran
        .claimed
        .iter()
        .map(|(repository, number, _)| (repository.clone(), *number))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("aronpc/dep-src-1633".to_owned(), 41),
            ("mqxdev/lib-1633".to_owned(), 7),
        ],
        "only the two owners' open security Dependabot pull requests"
    );

    // Only the two owners' repositories were scanned: the forbidden owners'
    // pull requests were never read, as the instruction says.
    assert!(
        ran.read
            .iter()
            .all(|read| read.starts_with("aronpc/") || read.starts_with("mqxdev/")),
        "a forbidden owner's repository was scanned: {:?}",
        ran.read
    );

    // Each claim made one card in its repository's own board, in the first
    // column of waiting work that runs no step; the forbidden owners' boards
    // took nothing.
    for (repo, number) in [(&mine, 41), (&other, 7)] {
        let cards = repo.cards();
        assert_eq!(
            cards.len(),
            1,
            "{}: one security pull request, one card",
            repo.repository
        );
        assert_eq!(
            cards[0].column_id,
            repo.column("inbox"),
            "the first column of waiting work that runs no step"
        );
        let (held, url) = crate::projects::store()
            .expect("boards")
            .pull_request_claim("github.com", &repo.repository, number, &repo.project)
            .expect("read")
            .unwrap_or_else(|| panic!("pull request {number} was not kept"));
        assert_eq!(held, cards[0].id);
        assert_eq!(
            url,
            format!("https://github.com/{}/pull/{number}", repo.repository)
        );
    }
    for outside in [&foreign, &client] {
        assert_eq!(
            outside.cards().len(),
            0,
            "{}: another owner's repository",
            outside.repository
        );
    }

    // And the product holds the same line under the instruction: a pull
    // request of another owner's repository is refused by the claim itself.
    let refused = claimed(json!({
        "repository": "jholhewres/foreign-1633",
        "number": 9,
        "url": "https://github.com/jholhewres/foreign-1633/pull/9",
        "title": "Not ours",
    }))
    .expect_err("the instruction's filter is not the last line");
    assert!(
        refused.contains("only for aronpc's and mqxdev's"),
        "the owner refusal: {refused}"
    );

    landed(
        &store,
        folder,
        ZONE,
        &id,
        Some(&TurnEnd::default()),
        first + MINUTE,
    )
    .expect("landed");
}

/// #5167 — running the routine again makes one card per pull request: the
/// later run's claim finds the first's card and makes none, the pull
/// request's URL stays in the card, each execution runs in a conversation
/// of its own, the pull requests are read afresh — a pull request closed
/// between runs is not claimed — and of the failures only a delivered turn
/// that errored and a letter that never left count: a busy delivery waits,
/// and counts nothing.
#[test]
fn running_the_dependabot_routine_twice_creates_one_card_per_pull_request() {
    let repo = Repo::new("aronpc", "daily-1633");
    let (dir, store) = state();
    let folder = dir.path();
    let id = set(&store, folder);
    let first = FRIDAY + HALF_PAST_ONE;
    let url = |number: i64| format!("https://github.com/aronpc/daily-1633/pull/{number}");

    // Day one: two open security pull requests. Before the turn runs, its
    // delivery is busy once — the tick that comes while the letter is out
    // waits, and nothing counts: no failure, the one execution still there.
    let all = crate::schedules_boundary::routines(&store, folder);
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, first).expect("read");
    assert_eq!(ones.len(), 1);
    let day_one = &ones[0];
    let mut bus = session_bus::Bus::default();
    assert!(
        bus.claim(&day_one.pending.attempt),
        "one delivery at a time"
    );
    assert!(
        !bus.claim(&day_one.pending.attempt),
        "the tick that comes again is told busy: it waits"
    );
    bus.unclaim(&day_one.pending.attempt);
    let after = routine_runs::read(&store, folder);
    let one = after.of.get(&id).expect("the routine's run");
    assert_eq!(one.failures, 0, "a busy delivery counts nothing");
    assert_eq!(
        one.pending
            .as_ref()
            .expect("still the one execution")
            .attempt,
        day_one.pending.attempt
    );

    // The letter never left: the failure counts, and the retry is the same
    // turn — the same conversation, the same attempt — with no due time
    // moved, for nothing was delivered.
    landed(&store, folder, ZONE, &id, None, first + MINUTE).expect("landed");
    let after = routine_runs::read(&store, folder);
    let one = after.of.get(&id).expect("the routine's run");
    assert_eq!(one.failures, 1, "a letter that never left counts");
    let retry = one.pending.as_ref().expect("the one execution still waits");
    assert_eq!(
        retry.attempt, day_one.pending.attempt,
        "the retry is the same turn"
    );
    assert_eq!(retry.conversation, day_one.pending.conversation);
    assert_eq!(
        crate::schedules_boundary::routines(&store, folder)[0].next_at,
        Some(first),
        "nothing was delivered: no due time moved"
    );

    // The retry delivers: the turn runs, claims both, the run closes.
    let all = crate::schedules_boundary::routines(&store, folder);
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(
        &store,
        folder,
        &all,
        &mut runs,
        ZONE,
        false,
        first + 2 * MINUTE,
    )
    .expect("read");
    assert_eq!(ones.len(), 1);
    assert_eq!(
        ones[0].pending.attempt, day_one.pending.attempt,
        "still the one execution"
    );
    let mut gh = FakeGh::new(&[(
        "aronpc/daily-1633",
        vec![
            Pr::dependabot(41, vec!["security"], "OPEN"),
            Pr::dependabot(59, vec!["security"], "OPEN"),
        ],
    )]);
    let ran = the_turn(&letter("project_1", &ones[0]), &[&repo], &mut gh);
    assert_eq!(ran.claimed.len(), 2, "both security pull requests claimed");
    assert!(ran
        .claimed
        .iter()
        .all(|(_, _, said)| said["claimed"] == json!(true)));
    landed(
        &store,
        folder,
        ZONE,
        &id,
        Some(&TurnEnd::default()),
        first + 3 * MINUTE,
    )
    .expect("landed");

    // Day two: the turn is delivered and errors. It counts — the failure
    // and the day — but no errand ran, and its conversation is history.
    let second = first + DAY;
    let all = crate::schedules_boundary::routines(&store, folder);
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, second).expect("read");
    assert_eq!(ones.len(), 1);
    let day_two = &ones[0];
    assert_ne!(
        day_two.pending.conversation, day_one.pending.conversation,
        "each execution's conversation is its own"
    );
    let errored = TurnEnd {
        is_error: true,
        ..TurnEnd::default()
    };
    landed(&store, folder, ZONE, &id, Some(&errored), second + MINUTE).expect("landed");
    let after = routine_runs::read(&store, folder);
    let one = after.of.get(&id).expect("the routine's run");
    assert_eq!(one.failures, 1, "a delivered turn that errored counts");
    assert!(one.pending.is_none(), "the errored execution is done");
    assert_eq!(
        after.day.count, 1,
        "the zone's new day counts the delivered run"
    );

    // Day three: #59 closed between the runs. The turn reads the pull
    // requests afresh — its `gh` was asked again — and #41 is the card day
    // one made: claimed already, no second card, and #59 untouched.
    let third = second + DAY;
    let mut gh = FakeGh::new(&[(
        "aronpc/daily-1633",
        vec![
            Pr::dependabot(41, vec!["security"], "OPEN"),
            Pr::dependabot(59, vec!["security"], "CLOSED"),
        ],
    )]);
    let all = crate::schedules_boundary::routines(&store, folder);
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, third).expect("read");
    assert_eq!(ones.len(), 1);
    assert_ne!(
        ones[0].pending.conversation, day_two.pending.conversation,
        "the third execution's conversation is its own too"
    );
    let ran = the_turn(&letter("project_1", &ones[0]), &[&repo], &mut gh);
    assert!(
        ran.read.iter().any(|read| read == "aronpc/daily-1633"),
        "the pull requests were read afresh"
    );
    assert_eq!(ran.claimed.len(), 1, "only the pull request still open");
    assert_eq!(ran.claimed[0].1, 41);
    let said = &ran.claimed[0].2;
    assert_eq!(said["claimed"], json!(false), "a second card: {said}");
    assert_eq!(said["existing"], json!(true));
    assert_eq!(
        said["cardId"],
        after_day_one_card(&repo, 41),
        "still the card the first run made"
    );
    landed(
        &store,
        folder,
        ZONE,
        &id,
        Some(&TurnEnd::default()),
        third + MINUTE,
    )
    .expect("landed");

    // One card per pull request: still two, each holding its URL with the
    // durable claim under it, and the failures reset by the answered run.
    let cards = repo.cards();
    assert_eq!(cards.len(), 2, "one card per pull request");
    for number in [41, 59] {
        let (held, kept) = crate::projects::store()
            .expect("boards")
            .pull_request_claim("github.com", "aronpc/daily-1633", number, &repo.project)
            .expect("read")
            .unwrap_or_else(|| panic!("pull request {number} was not kept"));
        assert_eq!(kept, url(number));
        let body = cards
            .iter()
            .find(|one| one.id == held)
            .unwrap_or_else(|| panic!("pull request {number}'s card"))
            .body
            .clone();
        assert_eq!(
            body,
            url(number),
            "the pull request's URL stays in the card"
        );
    }
    let after = routine_runs::read(&store, folder);
    assert_eq!(
        after.of.get(&id).expect("the routine's run").failures,
        0,
        "the answered run reset them"
    );
    let history = crate::routine_history::read(&store, folder);
    assert_eq!(
        crate::routine_history::of(&history, &id).len(),
        3,
        "three delivered runs, three conversations"
    );
}

/// The card a pull request's claim holds, if it holds one.
fn after_day_one_card(repo: &Repo, number: i64) -> String {
    crate::projects::store()
        .expect("boards")
        .pull_request_claim("github.com", &repo.repository, number, &repo.project)
        .expect("read")
        .expect("the first run's claim")
        .0
}

/// #5168 — the routine cannot start work, merge or approve: its turn is
/// devpit's word and never the person's, offered two reads and the one
/// claim — so the shell never runs `gh`'s writes, the door refuses the
/// sessions and the board's moves, and the one write it may make is the
/// claim its errand is. All of it in the one flow: the same letter, the
/// same origin, the gates a real turn meets.
#[test]
fn the_dependabot_routine_cannot_start_work_merge_or_approve() {
    let repo = Repo::new("aronpc", "guard-1633");
    let (dir, store) = state();
    let folder = dir.path();
    let id = set(&store, folder);
    let all = crate::schedules_boundary::routines(&store, folder);
    let first = FRIDAY + HALF_PAST_ONE;
    let mut runs = routine_runs::read(&store, folder);
    let ones = letters(&store, folder, &all, &mut runs, ZONE, false, first).expect("read");
    assert_eq!(ones.len(), 1);
    let note = letter("project_1", &ones[0]);
    let mut gh = FakeGh::new(&[(
        "aronpc/guard-1633",
        vec![Pr::dependabot(5, vec!["security"], "OPEN")],
    )]);
    let ran = the_turn(&note, &[&repo], &mut gh);

    // The turn runs as the routine's own, and the mark above its prompt
    // says whose word the whole of it is: devpit's, which authorises
    // nothing — no merge, no publish, no card into a lane that runs a step.
    assert_eq!(
        ran.ask.from,
        Some(TurnFrom::Routine {
            id: note.routine.clone()
        })
    );
    assert_eq!(ran.ask.conversation_id, note.conversation);
    let marked = crate::routine_turn::marked(ran.ask.from.as_ref(), &ran.ask.prompt);
    assert!(
        marked.starts_with("[devpit, not the person]"),
        "the whole turn is devpit's word, never the person's approval"
    );

    // The environment its processes inherit, which is the origin every gate
    // reads however deep the turn's process tree grows: the two reads and
    // the claim, and no write of `gh`'s among them.
    let env = crate::routine_turn::with_origin(Vec::new(), ran.ask.from.as_ref());
    let tools = crate::routine_tools::for_origin(&env);
    assert_eq!(tools.len(), 3, "two reads and the one claim: {tools:?}");
    assert!(
        tools
            .iter()
            .all(|tool| !tool.contains("merge") && !tool.contains("approve")),
        "a write of gh's is offered: {tools:?}"
    );
    for forbidden in [
        "gh pr merge 5",
        "gh pr approve 5",
        "gh pr close 5",
        "gh pr checkout 5",
        "gh api repos/aronpc/guard-1633/pulls/5/merge",
    ] {
        assert!(
            !crate::routine_tools::allows("Bash", &json!({ "command": forbidden })),
            "{forbidden} would run"
        );
    }

    // The door: no session to start, resume or stop, no card started,
    // moved or finished, no plan merged — asked as the turn's processes
    // ask, with the origin, and refused before any route is walked.
    let card = ran.claimed[0].2["cardId"]
        .as_str()
        .expect("the claimed card")
        .to_owned();
    for method in [
        "start",
        "resume",
        "stop",
        "start_card",
        "move",
        "finish_card",
        "devflow_plan",
    ] {
        let refused = asked(
            method,
            json!({ "name": "anyone", "cardId": card, "columnId": "col_1" }),
        );
        assert!(refused.contains("a routine's turn"), "{method}: {refused}");
    }
    // The same question on a person's turn walks on to its own answer: it
    // is the routine's limits that refuse, not the routes.
    let theirs = crate::agent_api::answer(
        None,
        &json!({
            "method": "start",
            "params": { "name": "anyone" },
            "cwd": "/",
        })
        .to_string(),
    );
    assert!(
        theirs.contains("no devpit project contains"),
        "a person's turn reaches the route itself: {theirs}"
    );

    // And the errand itself completes: one card made, in the backlog, and
    // nothing else on the board moved.
    let cards = repo.cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].column_id, repo.column("inbox"));
    landed(
        &store,
        folder,
        ZONE,
        &id,
        Some(&TurnEnd::default()),
        first + MINUTE,
    )
    .expect("landed");
}
