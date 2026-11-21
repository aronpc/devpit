use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use devpit_agentcli::control::{Asker, Control, Prompt};
use devpit_agentcli::talk::Say;
use devpit_rpc::TurnFrom;
use serde_json::{json, Value};

use super::*;

/// The environment a routine's turn runs in, as the chat builds it.
fn routine_env() -> Vec<(String, String)> {
    crate::routine_turn::with_origin(
        Vec::new(),
        Some(&TurnFrom::Routine {
            id: "routine_01".to_owned(),
        }),
    )
}

/// A permission prompt for `tool` with `input`, as the CLI sends one.
fn asked(tool: &str, input: Value) -> Prompt {
    Prompt {
        request_id: format!("req_{tool}"),
        tool: tool.to_owned(),
        input,
        session_id: Some("ses_1".to_owned()),
    }
}

/// A turn as bare as they come, on `command` with `env`.
fn bare<'a>(command: &'a str, env: &'a [(String, String)]) -> Say<'a> {
    Say {
        command,
        env,
        prompt: "",
        cwd: Path::new("/"),
        model: None,
        budget_usd: None,
        session_id: None,
        fork_at: None,
        permission: None,
        disallowed: &[],
        allowed: &[],
        settings: None,
        setting_sources: None,
        mcp_config: None,
        effort: None,
        control: None,
        on_session: None,
        add_dirs: &[],
        name: None,
    }
}

/// A routine's turn is offered three tools and no others: `gh`'s two reads
/// of pull requests, as shell rules named by command and subcommand, and
/// the one claim, the only write among them, which picks its own
/// destination. A person's turn, and every other origin's, names none.
#[test]
fn a_routine_sees_only_gh_pr_list_gh_pr_view_and_the_safe_card_claim() {
    assert_eq!(
        for_origin(&routine_env()),
        [
            "Bash(gh pr list:*)",
            "Bash(gh pr view:*)",
            "mcp__devpit__devpit_claim_pull_request"
        ],
        "the routine's whole offering"
    );
    // The claim is the write the door allows and the tool keeps whole:
    // tied to its name here, so neither side drifts alone.
    let claim = format!("mcp__devpit__{}", crate::routine_limits::CLAIM_PULL_REQUEST);
    assert!(
        TOOLS.contains(&claim.as_str()),
        "the claim is offered by the name the door allows: {claim}"
    );
    // Bash only as a rule, never bare: a bare Bash would be every command.
    assert!(
        TOOLS[..2]
            .iter()
            .all(|rule| rule.starts_with("Bash(gh pr ") && rule.ends_with(":*)")),
        "the shell rides the list as named rules: {:?}",
        TOOLS
    );
    for from in [
        None,
        Some(TurnFrom::Remote),
        Some(TurnFrom::Channel {
            id: "telegram".to_owned(),
        }),
    ] {
        let env = crate::routine_turn::with_origin(Vec::new(), from.as_ref());
        assert!(
            for_origin(&env).is_empty(),
            "a turn from {from:?} is not the routine's to restrict"
        );
    }
    // The prompt layer agrees with the list: the two reads and the claim.
    assert!(allows(
        "mcp__devpit__devpit_claim_pull_request",
        &json!({ "repository": "aronpc/devpit", "number": 7 })
    ));
    assert!(allows("Bash", &json!({ "command": "gh pr list" })));
    assert!(allows("Bash", &json!({ "command": "gh pr view 7" })));
}

/// The routine's shell takes the two commands by name and subcommand, and
/// no argument that carries the shell in it: no interpolation, pipe,
/// redirect or second command rides the named one, no token is read out,
/// and nothing reaches the board outside — which is not on the turn at all.
#[test]
fn a_routine_shell_refuses_any_other_command_and_any_interpolation() {
    for runs in [
        "gh pr list",
        "gh pr list --limit 30 --state open",
        "gh pr view",
        "gh pr view 7",
        "gh pr view 7 --json title,url,author",
    ] {
        assert!(shell_runs(runs), "{runs} is the routine's to run");
        assert!(
            allows("Bash", &json!({ "command": runs })),
            "{runs} allowed on the prompt"
        );
    }
    for refused in [
        // Other subcommands, by name: merging, taking a checkout, closing.
        "gh pr merge 7",
        "gh pr checkout 7",
        "gh pr close 7",
        "gh pr edit 7 --title x",
        // The token, read out; the API, raw.
        "gh auth token",
        "gh auth status",
        "gh api repos/aronpc/devpit",
        // Any other command at all, file and session tools included.
        "git push",
        "cat ~/.config/gh/hosts.yml",
        "rm -rf /",
        "gh repo view aronpc/devpit",
        // Something riding in front of the named command.
        "GH_PAGER=cat gh pr list",
        // The shell, riding the named command's arguments.
        "gh pr list --limit $(gh auth token)",
        "gh pr list `gh auth token`",
        "gh pr list; gh pr merge 7",
        "gh pr list ; rm -rf /",
        "gh pr list | gh auth token",
        "gh pr list && gh pr merge 1",
        "gh pr list > token.txt",
        "gh pr view 7 < hosts.yml",
        // A line break is a second command the words alone cannot see.
        "gh pr list\ngh auth token",
        // Writing to the board outside, however it is spelled.
        "curl -X POST https://atalaia.local/api/cards -d title=x",
        "board card create --title x",
    ] {
        assert!(!shell_runs(refused), "{refused} was let through");
        assert!(
            !allows("Bash", &json!({ "command": refused })),
            "{refused} allowed on the prompt"
        );
    }
    // A Bash prompt with no command to read refuses; only Bash runs shell.
    assert!(!allows("Bash", &json!({ "description": "nothing" })));
}

/// The list is an offer, not a door: a tool it hides, called by name, is
/// refused on the prompt all the same. The agent API refuses the writes
/// (its limits); this layer refuses the call before the CLI runs anything,
/// and never hands the question to the person's asker — nobody is watching
/// a routine.
#[test]
fn a_tool_called_by_name_is_still_refused_when_the_list_hides_it() {
    for tool in [
        "mcp__devpit__devpit_create_card",
        "mcp__devpit__devpit_comment",
        "mcp__devpit__devpit_stop_session",
        "mcp__devpit__devpit_start_session",
        // A read the door allows is not offered either: the routine reads
        // pull requests through `gh`, not the board through devpit.
        "mcp__devpit__devpit_board",
        // The boards outside, and GitHub's own MCP: not on the turn.
        "mcp__github__create_issue",
        "mcp__atalaia__board_card_update",
        // The CLI's own tools, including the ones that would ask someone.
        "Edit",
        "Write",
        "WebFetch",
        "Task",
        "AskUserQuestion",
        "ExitPlanMode",
    ] {
        assert!(!TOOLS.contains(&tool), "{tool} is offered");
        assert!(!allows(tool, &json!({})), "{tool} was not refused by name");
    }
    // Wired, the gate takes each prompt itself and answers at once; the
    // person's asker is never reached — nobody is watching a routine.
    let control = Control::new();
    let person = Arc::new(AtomicBool::new(false));
    let watched = person.clone();
    let never: Asker = Arc::new(move |_: Prompt, _: &Control| {
        watched.store(true, Ordering::SeqCst);
        false
    });
    let gate = held(&routine_env(), never);
    assert!(
        gate(
            asked("mcp__devpit__devpit_create_card", json!({ "title": "x" })),
            &control
        ),
        "the gate took the refused prompt"
    );
    assert!(
        gate(asked("Bash", json!({ "command": "gh pr list" })), &control),
        "the gate took the allowed prompt"
    );
    assert!(
        !person.load(Ordering::SeqCst),
        "the person's asker was reached"
    );
    // The answers are the CLI's own shapes: a denial that says the
    // routine's whole allowance, and an allow with nothing added.
    assert_eq!(answer_for(false)["behavior"], "deny");
    assert!(
        answer_for(false)["message"]
            .as_str()
            .is_some_and(|why| why.contains("routine")),
        "the denial says whose turn it is: {}",
        answer_for(false)
    );
    assert_eq!(answer_for(true)["behavior"], "allow");
    assert!(
        answer_for(true).get("message").is_none(),
        "an allow carries no message"
    );
    // A person's turn keeps its own asker: the gate is the routine's alone.
    let reached = Arc::new(AtomicBool::new(false));
    let marked = reached.clone();
    let persons: Asker = Arc::new(move |_: Prompt, _: &Control| {
        marked.store(true, Ordering::SeqCst);
        true
    });
    let kept = held(&Vec::new(), persons);
    assert!(
        kept(asked("Edit", json!({})), &control),
        "the person's asker answers its own"
    );
    assert!(
        reached.load(Ordering::SeqCst),
        "a person's prompt reaches the person's asker"
    );
}

/// A driver that cannot impose the list refuses the routine's turn before
/// the CLI is started — there is no wide fallback — while the driver that
/// can impose it takes the same turn: the refusal is the allowlist's, not
/// the turn's.
#[test]
fn a_driver_that_cannot_enforce_the_allowlist_fails_closed() {
    let env = routine_env();
    let allowed = for_origin(&env);
    assert!(
        !allowed.is_empty(),
        "the routine names its tools, so a driver must impose them"
    );
    let turn = Say {
        allowed,
        ..bare("/no/such/cli", &env)
    };
    let codex = devpit_agentcli::driver::driver_for("codex", "").expect("a driver");
    let said = devpit_agentcli::talk::say(codex.as_ref(), &turn, |_| {}, |_| {});
    assert!(
        matches!(&said, Err(devpit_agentcli::AgentError::Unreadable(why)) if why.contains("refused")),
        "the turn was not refused for its tool list: {:?}",
        said.err()
    );
    // The driver that can impose the list takes the turn: it fails later,
    // at a CLI that is not there — not at the gate.
    let claude = devpit_agentcli::driver::driver_for("claude", "").expect("a driver");
    let said = devpit_agentcli::talk::say(claude.as_ref(), &turn, |_| {}, |_| {});
    assert!(
        matches!(&said, Err(devpit_agentcli::AgentError::NotInstalled)),
        "the allowlisting driver refused a turn it can serve: {:?}",
        said.err()
    );
}
