use std::path::Path;

use super::*;
use devpit_rpc::Part;

fn turn(budget: Option<f64>) -> Say<'static> {
    Say {
        command: "claude",
        env: &[],
        prompt: "hi",
        cwd: Path::new("/work"),
        model: None,
        budget_usd: budget,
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

/// The flag the installed CLI knows. `--max-cost` is answered with
/// "error: unknown option '--max-cost'" before any work starts — measured
/// against Claude Code 2.1.270.
#[test]
fn a_capped_chat_turn_passes_the_flag_the_cli_accepts() {
    let argv = argv(&turn(Some(0.25)));
    let cap = argv
        .iter()
        .position(|a| a == "--max-budget-usd")
        .expect("no cap in the line");
    assert_eq!(argv[cap + 1], "0.25");
    assert!(!argv.iter().any(|a| a == "--max-cost"));
}

/// What a steer is matched against: measured on Claude Code 2.1.323, a message
/// written into a running turn comes back with `isReplay` and the `uuid` it was
/// sent with once the CLI takes it in.
#[test]
fn a_chat_turn_asks_the_cli_to_echo_what_it_is_sent() {
    assert!(argv(&turn(None))
        .iter()
        .any(|a| a == "--replay-user-messages"));
}

#[test]
fn an_uncapped_turn_names_no_cap() {
    assert!(!argv(&turn(None)).iter().any(|a| a.starts_with("--max")));
}

/// The session a turn ends in is the one the next turn resumes.
///
/// `/clear` starts a new session part way through a turn, so a turn can print
/// two ids. Keeping the first would resume straight back into the context
/// `/clear` dropped. Run against a stand-in for the CLI that prints both.
#[cfg(unix)]
#[test]
fn the_next_turn_resumes_the_session_this_one_ended_in() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\n\
         read -r _prompt\n\
         echo '{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"old\"}'\n\
         echo '{\"type\":\"system\",\"subtype\":\"local_command\",\"content\":\"cleared\",\"session_id\":\"new\"}'\n\
         echo '{\"type\":\"assistant\",\"uuid\":\"u-2\",\"parent_tool_use_id\":null,\"session_id\":\"new\",\"message\":{\"content\":[]}}'\n\
         echo '{\"type\":\"result\",\"subtype\":\"success\",\"session_id\":\"new\",\"total_cost_usd\":0}'\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");

    let command = cli.to_string_lossy().into_owned();
    let turn = Say {
        command: &command,
        env: &[],
        prompt: "/clear",
        cwd: dir.path(),
        model: None,
        budget_usd: None,
        session_id: Some("old"),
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
    };
    // A script written a moment ago can be "text file busy" to exec while
    // another test forks with it still open, and `say` reports any failed
    // spawn as NotInstalled. The script is there and executable, so that is
    // the only reason left: try again, a few times.
    let said = (0..5)
        .find_map(|_| {
            match crate::talk::say(&crate::driver::Claude::default(), &turn, |_| {}, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other),
            }
        })
        .expect("the stand-in never started")
        .expect("a turn");
    assert_eq!(said.session_id.as_deref(), Some("new"));
    // Where a rewind to this turn forks: the last message the agent wrote.
    assert_eq!(said.anchor.as_deref(), Some("u-2"));
}

/// A turn's CLI leads a process group of its own, so a forced stop can end
/// the tools it started with it. Run against a stand-in that says its group.
#[cfg(unix)]
#[test]
fn a_turns_cli_leads_a_process_group_of_its_own() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\n\
         read -r _prompt\n\
         group=$(ps -o pgid= -p $$ | tr -d ' ')\n\
         echo \"{\\\"type\\\":\\\"result\\\",\\\"subtype\\\":\\\"$group-$$\\\",\\\"total_cost_usd\\\":0}\"\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let mut turn = turn(None);
    turn.command = &command;
    turn.cwd = dir.path();
    let said = (0..5)
        .find_map(|_| {
            match crate::talk::say(&crate::driver::Claude::default(), &turn, |_| {}, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other),
            }
        })
        .expect("the stand-in never started")
        .expect("a turn");
    let told = said.end.stop_reason.expect("the stand-in's group");
    let (group, pid) = told.split_once('-').expect("group-pid");
    assert_eq!(group, pid, "the CLI is not its own group's leader");
}

#[test]
fn a_rewound_turn_forks_at_the_message_it_was_rewound_to() {
    let mut forked = turn(None);
    forked.session_id = Some("s-orig");
    forked.fork_at = Some("u-1");
    let line = argv(&forked);
    let resume = line.iter().position(|a| a == "--resume").expect("resumes");
    assert_eq!(line[resume + 1], "s-orig");
    assert!(line.iter().any(|a| a == "--fork-session"));
    assert!(line.iter().any(|a| a == "--resume-session-at=u-1"));

    // With no session there is nothing to fork from.
    let mut fresh = turn(None);
    fresh.fork_at = Some("u-1");
    assert!(!argv(&fresh).iter().any(|a| a.contains("fork")));
}

/// A turn runs under the account its profile names.
///
/// The environment is the only thing that says which account, and a turn
/// spawned without it answers from the default one without a word about it —
/// the same CLI, the same prompt, someone else's bill. The stand-in prints
/// what it was given, so the assertion is about the child's environment and
/// not about how this process happens to be configured.
#[cfg(unix)]
#[test]
fn a_chat_turn_runs_under_its_profile_env() {
    let env = vec![(
        "DEVPIT_ACCOUNT".to_owned(),
        "the-profile-account".to_owned(),
    )];
    assert_eq!(
        seen(&env, "DEVPIT_ACCOUNT"),
        "[the-profile-account]",
        "the turn did not run under the profile's environment"
    );
}

/// What the CLI of a chat turn finds in `var`, as a stand-in prints it.
#[cfg(unix)]
fn seen(env: &[(String, String)], var: &str) -> String {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    let script = format!(
        "#!/bin/sh\n\
         read -r _prompt\n\
         printf '{{\"type\":\"result\",\"subtype\":\"success\",\"session_id\":\"[%s]\",\"total_cost_usd\":0}}\\n' \"${var}\"\n"
    );
    std::fs::write(&cli, script).expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let turn = Say {
        command: &command,
        env,
        cwd: dir.path(),
        ..turn(None)
    };
    let said = (0..5)
        .find_map(|_| {
            match crate::talk::say(&crate::driver::Claude::default(), &turn, |_| {}, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other),
            }
        })
        .expect("the stand-in never started")
        .expect("a turn");
    said.session_id.expect("the stand-in named a session")
}

/// Claude Code leaves its Artifact tools out of a printing session unless
/// `CLAUDE_CODE_ARTIFACT` is set (measured on 2.1.327), so a chat had fewer
/// tools than a terminal of the same account, resumed or not.
#[cfg(unix)]
#[test]
fn a_chat_turn_is_offered_the_artifact_tools() {
    assert_eq!(seen(&[], "CLAUDE_CODE_ARTIFACT"), switch_expected());
}

/// `[1]`, or the value this run inherited: a suite run from a devpit chat has
/// one, and devpit leaves an inherited switch as it is.
fn switch_expected() -> String {
    let inherited = std::env::var("CLAUDE_CODE_ARTIFACT");
    format!("[{}]", inherited.as_deref().unwrap_or("1"))
}

/// A profile that turns them off keeps them off.
#[cfg(unix)]
#[test]
fn a_profile_that_turns_the_artifact_tools_off_keeps_them_off() {
    let off = vec![("CLAUDE_CODE_ARTIFACT".to_owned(), "0".to_owned())];
    assert_eq!(seen(&off, "CLAUDE_CODE_ARTIFACT"), "[0]");
}

/// A switch set where devpit was started is the person's, and left alone.
#[test]
fn an_artifact_switch_devpit_inherited_is_left_to_it() {
    assert_eq!(crate::talk_args::artifact_switch(&[], |_| true), None);
    assert_eq!(
        crate::talk_args::artifact_switch(&[], |_| false),
        Some(crate::talk_args::ARTIFACT_ENV)
    );
}

/// A supervised turn asks through devpit's `PreToolUse` hook; without the
/// settings that carry it, the CLI has nobody to ask and refuses every write.
#[test]
fn a_turn_carries_devpits_hook_settings_as_one_word() {
    let with = Say {
        settings: Some("/home/someone/.devpit/hooks.json"),
        ..turn(None)
    };
    let flags = argv(&with);
    assert!(flags.contains(&"--settings=/home/someone/.devpit/hooks.json".to_owned()));
    assert!(!argv(&turn(None))
        .iter()
        .any(|a| a.starts_with("--settings")));
}

/// A printing turn is offered `AskUserQuestion` and `ExitPlanMode` only when
/// something answers its permission prompts (measured on 2.1.318); the hook
/// in devpit's settings is what answers them.
#[test]
fn a_turn_devpit_hears_is_offered_the_questions_it_can_answer() {
    let with = Say {
        settings: Some("/home/someone/.devpit/hooks.json"),
        ..turn(None)
    };
    let flags = argv(&with);
    let at = flags
        .iter()
        .position(|a| a == "--permission-prompt-tool")
        .expect("no prompt tool in the line");
    assert_eq!(flags[at + 1], "stdio");
    assert!(!argv(&turn(None))
        .iter()
        .any(|a| a == "--permission-prompt-tool"));
}

/// A chat has the board's tools the way a terminal does: devpit's MCP file,
/// as one word so it cannot swallow the flag after it.
#[test]
fn a_chat_turn_is_handed_devpits_tools() {
    let with = Say {
        mcp_config: Some("/home/someone/.devpit/mcp.json"),
        ..turn(None)
    };
    assert!(argv(&with).contains(&"--mcp-config=/home/someone/.devpit/mcp.json".to_owned()));
    assert!(!argv(&turn(None))
        .iter()
        .any(|a| a.starts_with("--mcp-config")));
}

/// A turn can load the person's own settings alone, leaving out those a
/// repository carries; left unsaid, the CLI loads them all.
#[test]
fn a_turn_can_leave_out_the_settings_a_repository_carries() {
    let with = Say {
        setting_sources: Some("user"),
        ..turn(None)
    };
    assert!(argv(&with).contains(&"--setting-sources=user".to_owned()));
    assert!(!argv(&turn(None))
        .iter()
        .any(|a| a.starts_with("--setting-sources")));
}

#[test]
fn every_folder_it_may_reach_is_its_own_flag() {
    let dirs = ["/work/api".to_owned(), "/work/web app".to_owned()];
    let with = Say {
        add_dirs: &dirs,
        ..turn(None)
    };
    let said = argv(&with);
    assert!(said.contains(&"--add-dir=/work/api".to_owned()));
    assert!(said.contains(&"--add-dir=/work/web app".to_owned()));
    assert!(!argv(&turn(None)).iter().any(|a| a.starts_with("--add-dir")));
}

#[test]
fn every_refused_tool_is_its_own_flag() {
    let with = Say {
        disallowed: &["Edit", "Bash(git push *)"],
        ..turn(None)
    };
    let said = argv(&with);
    // One word each: the flag takes several, and the rule has a space in it.
    assert!(said.contains(&"--disallowedTools=Edit".to_owned()));
    assert!(said.contains(&"--disallowedTools=Bash(git push *)".to_owned()));
    assert!(!argv(&turn(None))
        .iter()
        .any(|a| a.starts_with("--disallowedTools")));
}

/// An orchestrator's sessions report to it by name. Unnamed, the CLI makes a
/// new one up for every process — `workspace-c9`, then `workspace-ff` — and a
/// report sent to the old one reaches nobody.
#[test]
fn a_named_turn_is_started_under_that_name() {
    let with = Say {
        name: Some("orchestrator-workspace"),
        ..turn(None)
    };
    let said = argv(&with);
    let at = said
        .iter()
        .position(|a| a == "--name")
        .expect("no name in the line");
    assert_eq!(said[at + 1], "orchestrator-workspace");
    assert!(!argv(&turn(None)).iter().any(|a| a == "--name"));
}

/// A CLI that fails before it answers — a session it cannot resume, say —
/// says why on stderr. The turn shows that line and ends as an error, rather
/// than an empty answer called "interrupted".
#[cfg(unix)]
#[test]
fn a_cli_that_fails_says_why_in_the_answer() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nread -r _prompt\necho 'No conversation found with session ID: abc' >&2\nexit 1\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let turn = Say {
        command: &command,
        cwd: dir.path(),
        ..turn(None)
    };
    let mut heard = Vec::new();
    let said = (0..5)
        .find_map(|_| {
            match crate::talk::say(
                &crate::driver::Claude::default(),
                &turn,
                |part| heard.push(part),
                |_| {},
            ) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other),
            }
        })
        .expect("the stand-in never started")
        .expect("a turn");
    assert!(said.end.is_error);
    let shown = format!("{heard:?}");
    assert!(shown.contains("No conversation found"), "{shown}");
}

/// A permission prompt the hook did not decide is answered on stdin; left
/// unanswered, the turn would wait on it for good.
#[cfg(unix)]
#[test]
fn a_permission_prompt_the_hook_left_is_answered_and_the_turn_goes_on() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nread -r _prompt\n\
         printf '%s\\n' '{\"type\":\"control_request\",\"request_id\":\"r1\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"Bash\",\"input\":{},\"decision_reason\":\"This command requires approval\"}}'\n\
         read -r reply\nprintf '%s\\n' \"$reply\" > \"$(dirname \"$0\")/reply\"\n\
         printf '{\"type\":\"result\",\"subtype\":\"success\",\"session_id\":\"s\",\"total_cost_usd\":0}\\n'\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let cwd = dir.path().to_path_buf();
    let (tell, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let turn = Say {
            command: &command,
            cwd: &cwd,
            ..turn(None)
        };
        let said = (0..5).find_map(|_| {
            match crate::talk::say(&crate::driver::Claude::default(), &turn, |_| {}, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other.is_ok()),
            }
        });
        let _ = tell.send(said);
    });
    let said = hear
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the turn waited on a prompt nobody answered");
    assert_eq!(said, Some(true));
    let reply = std::fs::read_to_string(dir.path().join("reply")).expect("a reply");
    assert!(reply.contains(r#""request_id":"r1""#), "{reply}");
    assert!(reply.contains(r#""behavior":"deny""#), "{reply}");
}

/// A CLI that writes more to stderr than a pipe holds still finishes its
/// turn: nobody reading it used to stop the CLI, and the turn with it.
#[cfg(unix)]
#[test]
fn a_cli_that_floods_stderr_still_finishes_its_turn() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nread -r _prompt\nhead -c 200000 /dev/zero | tr '\\0' x >&2\n\
         printf '{\"type\":\"result\",\"subtype\":\"success\",\"session_id\":\"s\",\"total_cost_usd\":0}\\n'\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let cwd = dir.path().to_path_buf();
    let (tell, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let turn = Say {
            command: &command,
            cwd: &cwd,
            ..turn(None)
        };
        let said = (0..5).find_map(|_| {
            match crate::talk::say(&crate::driver::Claude::default(), &turn, |_| {}, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other.map(|said| said.end.is_error)),
            }
        });
        let _ = tell.send(said);
    });
    let said = hear
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the turn hung on a full stderr pipe");
    assert!(
        !said.expect("started").expect("a turn"),
        "the turn ended as an error"
    );
}

/// What a stand-in CLI read back after putting a plan to its host on the
/// stdio prompt, when `asker` answers it.
#[cfg(unix)]
fn plan_answered_with(asker: crate::control::Asker) -> String {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nread -r _prompt\n\
         printf '%s\\n' '{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s-plan\"}'\n\
         printf '%s\\n' '{\"type\":\"control_request\",\"request_id\":\"r-plan\",\"request\":{\"subtype\":\"can_use_tool\",\"tool_name\":\"ExitPlanMode\",\"input\":{\"plan\":\"# Steps\\n1. read\"},\"tool_use_id\":\"toolu_p\"}}'\n\
         read -r reply\nprintf '%s\\n' \"$reply\" > \"$(dirname \"$0\")/reply\"\n\
         printf '{\"type\":\"result\",\"subtype\":\"success\",\"session_id\":\"s-plan\",\"total_cost_usd\":0}\\n'\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let cwd = dir.path().to_path_buf();
    let control = crate::control::Control::new();
    control.asks_with(asker);
    let (tell, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let turn = Say {
            command: &command,
            cwd: &cwd,
            control: Some(&control),
            ..turn(None)
        };
        let said = (0..5).find_map(|_| {
            match crate::talk::say(&crate::driver::Claude::default(), &turn, |_| {}, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other.is_ok()),
            }
        });
        let _ = tell.send(said);
    });
    let said = hear
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the plan was never answered");
    assert_eq!(said, Some(true));
    std::fs::read_to_string(dir.path().join("reply")).expect("a reply")
}

/// The host that takes a plan answers it later, from another thread, on the
/// same stdin the CLI asked on; until then the turn waits.
#[cfg(unix)]
#[test]
fn a_plan_is_approved_and_refused_on_the_stdio_permission_prompt() {
    let answering = |response: serde_json::Value| -> crate::control::Asker {
        std::sync::Arc::new(
            move |asked: crate::control::Prompt, control: &crate::control::Control| {
                assert_eq!(asked.tool, "ExitPlanMode");
                assert_eq!(asked.session_id.as_deref(), Some("s-plan"));
                assert_eq!(asked.input["plan"], "# Steps\n1. read");
                let (control, response) = (control.clone(), response.clone());
                std::thread::spawn(move || control.answer(&asked.request_id, response));
                true
            },
        )
    };
    let approved = plan_answered_with(answering(
        serde_json::json!({ "behavior": "allow", "updatedInput": { "plan": "# Steps" } }),
    ));
    let approved: serde_json::Value = serde_json::from_str(&approved).expect("json");
    assert_eq!(approved["type"], "control_response");
    assert_eq!(approved["response"]["request_id"], "r-plan");
    assert_eq!(approved["response"]["response"]["behavior"], "allow");

    let refused = plan_answered_with(answering(
        serde_json::json!({ "behavior": "deny", "message": "Keep planning" }),
    ));
    let refused: serde_json::Value = serde_json::from_str(&refused).expect("json");
    assert_eq!(refused["response"]["response"]["behavior"], "deny");
    assert_eq!(refused["response"]["response"]["message"], "Keep planning");
}

/// devpit's four modes are Claude Code's own words, each on its line as is.
#[test]
fn each_mode_is_claudes_own_permission_mode_on_the_line() {
    for mode in ["manual", "acceptEdits", "bypassPermissions", "plan"] {
        let with = Say {
            permission: Some(mode),
            ..turn(None)
        };
        let line = argv(&with);
        let at = line
            .iter()
            .position(|one| one == "--permission-mode")
            .expect("the mode is on the line");
        assert_eq!(line[at + 1], mode);
    }
    assert!(!argv(&turn(None))
        .iter()
        .any(|one| one == "--permission-mode"));
}

/// A stand-in that writes one line past the ceiling, starting the way `head`
/// says, and then keeps the pipe busy as a runaway CLI would.
#[cfg(unix)]
fn runaway(dir: &Path, head: &str) -> String {
    use std::os::unix::fs::PermissionsExt;

    let cli = dir.join("fake-claude");
    let over = crate::bounded_lines::MOST_LINE_BYTES + 1024 * 1024;
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\nread -r _prompt\nprintf '%s' '{head}'\n\
             head -c {over} /dev/zero | tr '\\0' x\n\
             printf '\"}}}}}}\\n'\nsleep 30\n"
        ),
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    cli.to_string_lossy().into_owned()
}

#[cfg(unix)]
fn say_to(command: &str, cwd: &Path) -> (crate::talk::Said, String) {
    let turn = Say {
        command,
        cwd,
        prompt: "go",
        ..turn(None)
    };
    let mut text = String::new();
    let said = (0..5)
        .find_map(|_| {
            let mut on = |part: Part| {
                if let Part::Text { text: more, .. } = part {
                    text.push_str(&more);
                }
            };
            match crate::talk::say(&crate::driver::Claude::default(), &turn, &mut on, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other),
            }
        })
        .expect("the stand-in never started")
        .expect("a turn");
    (said, text)
}

/// One line past the ceiling must not be held: the turn ends with an error
/// at once, without waiting for the CLI to finish, whatever the line said it was.
#[cfg(unix)]
#[test]
fn an_oversized_permission_prompt_line_ends_the_turn_with_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let command = runaway(
        dir.path(),
        r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":""#,
    );
    let started = std::time::Instant::now();
    let (said, text) = say_to(&command, dir.path());
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    assert!(said.end.is_error);
    assert_eq!(said.end.stop_reason.as_deref(), Some("output_too_large"));
    assert!(text.contains("longer than"), "{text}");
}

#[cfg(unix)]
#[test]
fn an_oversized_cancel_request_line_ends_the_turn_with_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let command = runaway(
        dir.path(),
        r#"{"type":"control_cancel_request","request_id":"r1","request":{"subtype":"can_use_tool","input":{"x":""#,
    );
    let (said, text) = say_to(&command, dir.path());
    assert!(said.end.is_error);
    assert_eq!(said.end.stop_reason.as_deref(), Some("output_too_large"));
    assert!(text.contains("longer than"), "{text}");
}

/// What a stand-in CLI was started with, one argument per line, for a turn
/// offered `named` tools and no others.
#[cfg(unix)]
fn started_args(named: &'static [&'static str]) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nread -r _prompt\nprintf '%s\\n' \"$@\" > \"$0.args\"\n\
         printf '{\"type\":\"result\",\"subtype\":\"success\",\"session_id\":\"s\",\"total_cost_usd\":0}\\n'\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let turn = Say {
        command: &command,
        cwd: dir.path(),
        allowed: named,
        ..turn(None)
    };
    (0..5)
        .find_map(|_| {
            match crate::talk::say(&crate::driver::Claude::default(), &turn, |_| {}, |_| {}) {
                Err(crate::AgentError::NotInstalled) => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    None
                }
                other => Some(other),
            }
        })
        .expect("the stand-in never started")
        .expect("a turn");
    std::fs::read_to_string(dir.path().join("fake-claude.args"))
        .expect("the stand-in noted its line")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A routine names the tools its turn is offered — shell rules included —
/// and each name reaches the CLI as its own word: nothing is joined, split
/// or handed to a shell on the way.
#[cfg(unix)]
#[test]
fn a_routine_turn_is_started_with_only_its_named_tools() {
    const NAMED: &[&str] = &["Bash(gh pr list:*)", "Bash(gh pr view:*)", "Read"];
    let said = started_args(NAMED);
    for tool in NAMED {
        assert!(
            said.contains(&format!("--tools={tool}")),
            "the named tool did not reach the CLI as its own word: {said:?}"
        );
    }
    assert_eq!(
        said.iter().filter(|one| one.starts_with("--tools")).count(),
        NAMED.len(),
        "the CLI was started with tools the routine did not name: {said:?}"
    );
    assert!(
        !started_args(&[])
            .iter()
            .any(|one| one.starts_with("--tools")),
        "a turn that names no tool was started with a tool list"
    );
}

/// An allowed list says which tools exist; the denials say which of anything
/// are refused. One is not the other's replacement, and both stay on the line.
#[test]
fn an_allowed_tool_list_does_not_remove_explicit_denials() {
    let with = Say {
        allowed: &["Bash(gh pr list:*)", "Read"],
        disallowed: &["Edit"],
        ..turn(None)
    };
    let said = argv(&with);
    assert!(said.contains(&"--tools=Bash(gh pr list:*)".to_owned()));
    assert!(said.contains(&"--tools=Read".to_owned()));
    assert!(said.contains(&"--disallowedTools=Edit".to_owned()));
}

/// A driver that cannot impose a tool list refuses the turn before the CLI
/// is started, rather than run it with every tool: falling back to wide
/// access is the one failure a routine must not have.
#[cfg(unix)]
#[test]
fn a_driver_without_tool_allowlisting_refuses_a_routine_turn() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;

    struct Plain;
    impl crate::driver::Driver for Plain {
        fn name(&self) -> &'static str {
            "plain"
        }
        fn wire(&self) -> Arc<dyn crate::wire::Wire> {
            Arc::new(crate::wire::Claude)
        }
        fn models(&self) -> &'static [&'static str] {
            &[]
        }
        fn read(&self, _line: &str) -> crate::driver::Read {
            crate::driver::Read::Nothing
        }
        fn session(&self, _line: &str) -> Option<String> {
            None
        }
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let cli = dir.path().join("fake-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\nread -r _prompt\ntouch ran\n\
         printf '{\"type\":\"result\",\"subtype\":\"success\",\"session_id\":\"s\",\"total_cost_usd\":0}\\n'\n",
    )
    .expect("script");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let command = cli.to_string_lossy().into_owned();
    let turn = Say {
        command: &command,
        cwd: dir.path(),
        allowed: &["Read"],
        ..turn(None)
    };
    let said = crate::talk::say(&Plain, &turn, |_| {}, |_| {});
    assert!(
        matches!(&said, Err(crate::AgentError::Unreadable(_))),
        "the turn was not refused: {:?}",
        said.err()
    );
    assert!(
        !dir.path().join("ran").exists(),
        "the CLI was started anyway"
    );
}
