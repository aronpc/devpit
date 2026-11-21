//! The contract of runnable routines: a free prompt on one cadence, the four
//! warnings as they were saved, a turn that names its routine, and what a
//! screen needs of how a routine's runs stand.

use serde_json::json;

use super::*;
use crate::conversation::TurnFrom;
use crate::threads::Thread;

/// One of the four as the closed format saved it, with everything a kept
/// routine carries beside it.
fn saved(kind: &str) -> String {
    format!(
        r#"{{
            "id": "routine_01",
            "kind": "{kind}",
            "minute": 540,
            "days": [1, 2, 3, 4, 5],
            "zone": "America/Sao_Paulo",
            "offsetMinutes": -180,
            "paused": true,
            "lastRun": 1794528000,
            "nextAt": 1794614400
        }}"#
    )
}

/// A routine is a free prompt on one cadence: a time on days in a zone, or
/// an interval.
#[test]
fn the_routine_contract_carries_a_free_prompt_and_one_cadence() {
    let fixed = Routine::Prompt {
        prompt: "Read the CI of every open pull request and tell me what fails.".to_owned(),
        cadence: Cadence::Fixed {
            minute: 8 * 60 + 30,
            days: vec![1, 2, 3, 4, 5],
            zone: "America/Sao_Paulo".to_owned(),
            offset_minutes: -180,
        },
    };
    assert_eq!(
        serde_json::to_value(&fixed).unwrap(),
        json!({
            "kind": "prompt",
            "prompt": "Read the CI of every open pull request and tell me what fails.",
            "cadence": {
                "kind": "fixed",
                "minute": 510,
                "days": [1, 2, 3, 4, 5],
                "zone": "America/Sao_Paulo",
                "offsetMinutes": -180
            }
        })
    );
    let every = Routine::Prompt {
        prompt: "Look for cards waiting in review.".to_owned(),
        cadence: Cadence::Interval { every_minutes: 30 },
    };
    assert_eq!(
        serde_json::to_value(&every).unwrap(),
        json!({
            "kind": "prompt",
            "prompt": "Look for cards waiting in review.",
            "cadence": { "kind": "interval", "everyMinutes": 30 }
        })
    );
    assert_eq!(
        serde_json::from_value::<Routine>(serde_json::to_value(&every).unwrap()).unwrap(),
        every
    );
}

/// The closed format as it was saved still reads: `morning`, `ci`, `prs` and
/// `review` become the warning they named, and everything else about the
/// routine stays where it was. Written back, a carried warning takes the open
/// shape — the disk is rewritten only when the person saves, and as this.
#[test]
fn the_four_warnings_as_saved_still_read() {
    for (closed, warning) in [
        ("morning", RoutineKind::Morning),
        ("ci", RoutineKind::Ci),
        ("prs", RoutineKind::Prs),
        ("review", RoutineKind::Review),
    ] {
        let kept: Kept = serde_json::from_str(&saved(closed)).expect("the closed format reads");
        assert_eq!(
            kept.routine,
            Routine::Warning {
                warning,
                minute: 540,
                days: vec![1, 2, 3, 4, 5],
                zone: "America/Sao_Paulo".to_owned(),
                offset_minutes: -180,
            }
        );
        assert_eq!(kept.id, "routine_01");
        assert!(kept.paused);
        assert_eq!(kept.last_run, Some(1794528000));
        assert_eq!(kept.next_at, Some(1794614400));
    }
    let kept: Kept = serde_json::from_str(&saved("morning")).unwrap();
    assert_eq!(
        serde_json::to_value(&kept.routine).unwrap(),
        json!({
            "kind": "warning",
            "warning": "morning",
            "minute": 540,
            "days": [1, 2, 3, 4, 5],
            "zone": "America/Sao_Paulo",
            "offsetMinutes": -180
        })
    );
}

/// A turn a routine started names it, as a turn from the Remote or a channel
/// names where the person sent it.
#[test]
fn a_routine_turn_names_the_routine_that_started_it() {
    assert_eq!(
        serde_json::to_value(TurnFrom::Routine {
            id: "routine_01".to_owned()
        })
        .unwrap(),
        json!({ "kind": "routine", "id": "routine_01" })
    );
    assert_eq!(
        serde_json::from_value::<TurnFrom>(json!({ "kind": "routine", "id": "routine_01" }))
            .unwrap(),
        TurnFrom::Routine {
            id: "routine_01".to_owned()
        }
    );
}

/// A schedule says what a routine's runs did and what stopped them: a run
/// waiting, failures, how many today, the day's ceiling, and the
/// conversations the routine started.
#[test]
fn a_schedule_reports_pending_failures_daily_runs_and_conversations() {
    let schedule = Schedule {
        id: "routine_01".to_owned(),
        kind: ScheduleKind::Routine,
        title: "CI watch".to_owned(),
        at: Some(1794614400.0),
        project_id: Some("orchestrator".to_owned()),
        project: Some("Devpit".to_owned()),
        card_number: None,
        routine: None,
        state: ScheduleState::Waiting,
        last_run: Some(1794528000.0),
        runs: Some(RoutineRuns {
            pending: true,
            failures: 2,
            today: 7,
            capped: false,
            conversations: vec!["conversation_9".to_owned()],
        }),
    };
    assert_eq!(
        serde_json::to_value(&schedule).unwrap(),
        json!({
            "id": "routine_01",
            "kind": "routine",
            "title": "CI watch",
            "at": 1794614400.0,
            "projectId": "orchestrator",
            "project": "Devpit",
            "cardNumber": null,
            "routine": null,
            "state": "waiting",
            "lastRun": 1794528000.0,
            "runs": {
                "pending": true,
                "failures": 2,
                "today": 7,
                "capped": false,
                "conversations": ["conversation_9"]
            }
        })
    );
}

/// A conversation names the routine that started it, so its row can say so.
#[test]
fn a_thread_names_the_routine_that_started_it() {
    let thread = Thread {
        id: "conversation_9".to_owned(),
        title: "Read the CI of every open pull request".to_owned(),
        profile: "claude".to_owned(),
        model: None,
        cost_usd: 0.25,
        last_at: 1794614400.0,
        cwd: None,
        marks: Default::default(),
        routine: Some("routine_01".to_owned()),
    };
    assert_eq!(
        serde_json::to_value(&thread).unwrap(),
        json!({
            "id": "conversation_9",
            "title": "Read the CI of every open pull request",
            "profile": "claude",
            "model": null,
            "costUsd": 0.25,
            "lastAt": 1794614400.0,
            "cwd": null,
            "marks": {
                "name": null,
                "pinned": false,
                "settled": false,
                "snoozedUntil": null,
                "unread": false,
                "archived": false
            },
            "routine": "routine_01"
        })
    );
}
