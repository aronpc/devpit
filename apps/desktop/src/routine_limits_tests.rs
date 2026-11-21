use serde_json::json;

use super::*;

/// One question posted to the agent API, as a tool of the turn posts it:
/// `method`, from a folder no project holds, carrying `origin` when it has
/// one. Asked this way, anything that passes the limits fails on the
/// project — which is what tells the limits' refusal from every other
/// error.
fn the_answer(method: &str, origin: Option<&str>) -> String {
    crate::agent_api::answer(
        None,
        &json!({
            "method": method,
            "params": { "name": "anyone", "cardId": "card_1", "columnId": "col_1",
                        "title": "a title", "body": "some words", "text": "some words" },
            "cwd": "/",
            "turnOrigin": origin,
        })
        .to_string(),
    )
}

/// A routine never starts, resumes or stops a session: the question is
/// refused before any session is so much as looked for, and the same
/// question from a turn carrying no origin walks on to the route and its
/// own answer.
#[test]
fn a_routine_never_starts_resumes_or_stops_a_session() {
    for method in ["start", "resume", "stop"] {
        let refused = the_answer(method, Some(ROUTINE));
        assert!(refused.contains("a routine's turn"), "{method}: {refused}");
        let theirs = the_answer(method, None);
        assert!(
            theirs.contains("no devpit project contains"),
            "{method}: a person's turn reaches the route itself: {theirs}"
        );
    }
}

/// A routine never moves a card — into a lane that runs a step or any other
/// — and writes nothing generic to the board either. Its move is refused by
/// the limits before the lane is even looked at, where a person's move into
/// the step lane is the lane's own gate that refuses it.
#[test]
fn a_routine_never_moves_a_card_into_a_step_or_performs_a_generic_board_write() {
    for method in [
        "move",
        "create",
        "update",
        "comment",
        "comment_edit",
        "comment_delete",
        "start_card",
        "finish_card",
        "handoff",
    ] {
        let refused = the_answer(method, Some(ROUTINE));
        assert!(refused.contains("a routine's turn"), "{method}: {refused}");
    }
    let store = crate::projects::store().expect("store");
    let dir = tempfile::tempdir().expect("tempdir");
    let project = store.add_project(dir.path(), None).expect("project");
    store.ensure_board(&project).expect("board");
    let lane = store.columns(&project).expect("columns")[0].id.clone();
    let card = store
        .create_card(&project, &lane, "A card", "")
        .expect("card");
    let step = store
        .create_step(&project, "command", "tests", r#"{"command":"make"}"#, false)
        .expect("step");
    store
        .set_column_step(&lane, Some(&step))
        .expect("a lane that runs a step");
    let moving = |origin: Option<&str>| {
        crate::agent_api::answer(
            None,
            &json!({
                "method": "move",
                "params": { "cardId": card, "columnId": lane },
                "cwd": dir.path().display().to_string(),
                "turnOrigin": origin,
            })
            .to_string(),
        )
    };
    let refused = moving(Some(ROUTINE));
    assert!(
        refused.contains("a routine's turn"),
        "the limits, not the lane: {refused}"
    );
    let theirs = moving(None);
    assert!(
        theirs.contains("runs a step"),
        "a person's move onto the step lane is the gate's to refuse: {theirs}"
    );
}

/// A routine never merges a plan, publishes an approval, nor sends or
/// drafts the person's words — and the one write it may make is claiming a
/// pull request, which the limits let through however the tool itself
/// answers.
#[test]
fn a_routine_never_merges_publishes_approval_or_sends_a_persons_words() {
    for method in [
        "devflow_plan",            // a merge or a cut, applied
        "project_agent_proposals", // an approval, published
        "devflow_publish",
        "draft",      // the person's words, drafted
        "send_draft", // and sent
    ] {
        let refused = the_answer(method, Some(ROUTINE));
        assert!(refused.contains("a routine's turn"), "{method}: {refused}");
    }
    let claimed = the_answer(CLAIM_PULL_REQUEST, Some(ROUTINE));
    assert!(
        !claimed.contains("a routine's turn"),
        "the claim is the routine's one write: {claimed}"
    );
}

/// A session descended from a routine keeps the same limits. Descent is the
/// environment: every process the turn's CLI starts — a tool's command, a
/// subagent, a hook — inherits the origin and asks as itself, under its own
/// author, folder and config. The limits read none of that, only the
/// origin, so whoever asks on one is refused — and the same asker, on a
/// turn of the person's, is not.
#[test]
fn a_session_descended_from_a_routine_keeps_the_same_limits() {
    let descended = |author: &str, cwd: &str, config: Option<&str>, origin: Option<&str>| {
        crate::agent_api::answer(
            None,
            &json!({
                "method": "draft",
                "params": { "name": "anyone", "text": "ship it" },
                "cwd": cwd,
                "author": author,
                "configDir": config,
                "turnOrigin": origin,
            })
            .to_string(),
        )
    };
    for (author, cwd, config) in [
        ("", "/", None),
        ("agt-subagent", "/nowhere", Some("/nowhere/.config")),
        ("agt-hook", "/", None),
    ] {
        let refused = descended(author, cwd, config, Some(ROUTINE));
        assert!(
            refused.contains("a routine's turn"),
            "{author} asking from {cwd}: {refused}"
        );
        let theirs = descended(author, cwd, config, None);
        assert!(
            !theirs.contains("a routine's turn"),
            "{author} asking on the person's turn: {theirs}"
        );
    }
}

/// Every route the agent API answers has its side said for a routine, read
/// or write — no route in both lists, no route in neither, and no name in a
/// list the API does not answer. A method added to the API without a side
/// fails here, and until it has one a routine is refused it.
#[test]
fn every_route_the_agent_api_answers_has_a_side_said_for_a_routine() {
    // `status` and `pair` are answered before the method list is checked;
    // the list carries every other route.
    let mut answered: Vec<&str> = crate::agent_api::METHODS.to_vec();
    answered.extend(["status", "pair"]);
    for method in &answered {
        let (read, write) = (READS.contains(method), WRITES.contains(method));
        assert!(read != write, "`{method}` has no side said for a routine");
        assert_eq!(
            may_ask(Some(ROUTINE), method).is_ok(),
            read,
            "`{method}`: the limits follow the side said"
        );
    }
    for said in READS.iter().chain(WRITES.iter()) {
        assert!(
            answered.contains(said),
            "`{said}` is no route the API answers"
        );
    }
    // A route neither list knows is refused, as a question and not just as
    // a name: deny-by-default, so a route new to the API arrives already
    // denied to routines.
    assert!(may_ask(Some(ROUTINE), "route_added_tomorrow").is_err());
    assert!(may_ask(None, "route_added_tomorrow").is_ok());
    let said = crate::agent_api::answer(
        None,
        &json!({ "method": "route_added_tomorrow", "cwd": "/", "turnOrigin": ROUTINE }).to_string(),
    );
    assert!(said.contains("a routine's turn"), "{said}");
    // And the one write a routine may make, whatever the API answers today.
    assert!(may_ask(Some(ROUTINE), CLAIM_PULL_REQUEST).is_ok());
}
