use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Mutex;

use devpit_agentcli::talk::Say;
use devpit_rpc::{Part, TurnFrom};

use super::*;

/// The environment is the process's own: a test that touches the origin
/// variable holds this, so none reads another's half-set.
static HELD: Mutex<()> = Mutex::new(());

/// [`HELD`], held: a poisoned lock is still a lock — one failed test does
/// not stop its neighbour asking.
fn held() -> std::sync::MutexGuard<'static, ()> {
    HELD.lock().unwrap_or_else(|held| held.into_inner())
}

/// The origin variable, set for the span of one question and no longer:
/// dropped even when the test fails inside that span.
struct SetForTheAsk;

impl Drop for SetForTheAsk {
    fn drop(&mut self) {
        std::env::remove_var(devpit_agentapi::origin::ORIGIN_ENV);
    }
}

/// Sets the origin a routine's processes inherit, to ask one question under.
fn set_for_the_ask() -> SetForTheAsk {
    std::env::set_var(
        devpit_agentapi::origin::ORIGIN_ENV,
        devpit_agentapi::origin::ROUTINE,
    );
    SetForTheAsk
}

/// The routine a test's turn comes from.
fn routine() -> Option<TurnFrom> {
    Some(TurnFrom::Routine {
        id: "routine_01".to_owned(),
    })
}

/// A turn as bare as they come, on `command`.
fn turn<'a>(command: &'a str, env: &'a [(String, String)]) -> Say<'a> {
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

/// One question to a devpit that answers like the app's, asked from this
/// process's environment as a tool's would be: the body it posted.
fn asked_of_a_tool() -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::fs::write(
        dir.path().join("hook-endpoint"),
        format!("http://127.0.0.1:{port}/hook"),
    )
    .expect("endpoint");
    std::fs::write(dir.path().join("hook-auth"), "x-devpit-hook: s3cret\n").expect("auth");
    let served = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut seen = vec![0u8; 8192];
        let read = stream.read(&mut seen).expect("read");
        let body = r#"{"ok":[]}"#;
        let _ = stream.write_all(
            format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        );
        String::from_utf8_lossy(&seen[..read]).into_owned()
    });
    let answer =
        devpit_agentapi::client::ask(dir.path(), "methods", serde_json::json!({}), dir.path())
            .expect("answered");
    assert_eq!(answer, serde_json::json!([]), "the answer is unwrapped");
    let request = served.join().expect("served");
    request
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or_default()
        .to_owned()
}

/// A routine's prompt is devpit's message, on the transcript and to the CLI,
/// and never the person's: not their word, and no yes in it authorises
/// anything, where the same words from the person would.
#[test]
fn a_routine_prompt_is_a_devpit_message_and_never_the_persons() {
    let said = marked(routine().as_ref(), "✅ send it");
    assert!(
        said.starts_with("[devpit, not the person]"),
        "the mark heads the message: {said}"
    );
    assert!(
        said.contains("devpit started this turn"),
        "it says whose turn it is: {said}"
    );
    assert!(
        said.ends_with("✅ send it"),
        "the prompt rides under it whole"
    );
    // The transcript's message carries the mark, as the CLI's prompt does.
    let (asked, _) = crate::chat_turn::messages("turn_1", &said, 0.0);
    assert!(
        matches!(&asked.parts[..], [Part::Text { text, .. }] if text == &said),
        "what the transcript writes is the marked message"
    );
    // Not the person's: no Said comes out of it, so nothing it holds — a yes
    // mark included — can authorise a draft or anything else.
    assert_eq!(
        devpit_agentcli::person::said_in("said_1", &said),
        None,
        "a routine's turn is no one's word"
    );
    assert!(
        devpit_agentcli::person::said_in("said_2", "✅ send it").is_some(),
        "the person's own words still count"
    );
}

/// The origin a routine's turn sets is in the environment of every process
/// the CLI starts — a tool's command, and the subagent that is that
/// command's own child — and the agent API reads it back off that
/// environment with every question, never out of the model's own words.
#[test]
fn a_routine_turn_carries_its_origin_into_every_tool_call() {
    let env = with_origin(Vec::new(), routine().as_ref());
    assert!(
        env.contains(&(
            devpit_agentapi::origin::ORIGIN_ENV.to_owned(),
            devpit_agentapi::origin::ROUTINE.to_owned()
        )),
        "the named variable, under its name"
    );
    // A tool call is a process the CLI spawns: it inherits the environment.
    let child = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            "printf %s \"${}\"",
            devpit_agentapi::origin::ORIGIN_ENV
        ))
        .envs(env.iter().cloned())
        .output()
        .expect("the tool's process ran");
    assert_eq!(
        String::from_utf8_lossy(&child.stdout),
        devpit_agentapi::origin::ROUTINE,
        "a tool call reads the origin off its environment"
    );
    // A subagent is that process's own child: still there, unasked.
    let subagent = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            "sh -c 'printf %s \"${}\"'",
            devpit_agentapi::origin::ORIGIN_ENV
        ))
        .envs(env.iter().cloned())
        .output()
        .expect("the subagent ran");
    assert_eq!(
        String::from_utf8_lossy(&subagent.stdout),
        devpit_agentapi::origin::ROUTINE,
        "a subagent inherits it in turn"
    );
    // And the agent API is told: a question asked from that environment
    // carries the origin, and the app reads it as part of the question.
    let _held = held();
    let _set = set_for_the_ask();
    let body = asked_of_a_tool();
    drop(_set);
    assert!(
        body.contains(r#""turnOrigin":"routine""#),
        "the question carries the origin: {body}"
    );
    assert!(
        crate::agent_api::answer(None, &body).starts_with(r#"{"ok""#),
        "the app reads a question that carries it"
    );
    let broken = body.replace(r#""turnOrigin":"routine""#, r#""turnOrigin":5"#);
    assert!(
        crate::agent_api::answer(None, &broken).contains("that is not a question devpit reads"),
        "the origin is part of the question the app reads, not decoration"
    );
}

/// A session the person turns is not a routine's: no origin in its
/// environment — not even one that came in from elsewhere — and no mark on
/// its prompt; its questions carry no origin either.
#[test]
fn a_regular_session_has_no_routine_origin() {
    for from in [
        None,
        Some(TurnFrom::Remote),
        Some(TurnFrom::Channel {
            id: "telegram".to_owned(),
        }),
    ] {
        let env = with_origin(Vec::new(), from.as_ref());
        assert!(
            !env.iter()
                .any(|(key, _)| key == devpit_agentapi::origin::ORIGIN_ENV),
            "no origin on a turn from {from:?}"
        );
        assert_eq!(
            marked(from.as_ref(), "hello"),
            "hello",
            "no mark on a turn from {from:?}"
        );
    }
    // Whatever a profile's own environment says, a regular session's turn
    // does not carry it: the variable is the turn's to set or to clear.
    let poisoned = vec![(
        devpit_agentapi::origin::ORIGIN_ENV.to_owned(),
        devpit_agentapi::origin::ROUTINE.to_owned(),
    )];
    assert!(
        with_origin(poisoned, None).is_empty(),
        "cleared, not inherited"
    );
    // And a question asked with no origin in the environment carries none —
    // the key sits empty, as `configDir` does — and is read all the same.
    let _held = held();
    std::env::remove_var(devpit_agentapi::origin::ORIGIN_ENV);
    let body = asked_of_a_tool();
    assert!(
        body.contains(r#""turnOrigin":null"#),
        "a regular session's question carries no origin: {body}"
    );
    assert!(
        crate::agent_api::answer(None, &body).starts_with(r#"{"ok""#),
        "and is answered as any question is"
    );
}

/// A routine's turn names the only tools it may be offered, and carries its
/// origin: both are of the start itself, so a resident process started
/// without them — every tool, no origin, the person's own — is not the one
/// to take it. The key that decides reuse says so, and a switch, which only
/// moves a living process's model and mode, is never offered.
#[test]
fn a_routine_turn_does_not_reuse_an_unrestricted_resident_process() {
    let env = with_origin(Vec::new(), routine().as_ref());
    let person = turn("claude", &[]);
    let routine_turn = Say {
        allowed: &["Bash", "Read"],
        env: &env,
        ..turn("claude", &[])
    };
    assert_ne!(
        crate::chat_resident::started_as(&routine_turn),
        crate::chat_resident::started_as(&person),
        "a restricted, originated turn is not the process the person started"
    );
    // The next routine turn, on the same terms, is: the process a routine
    // starts is the one its next run reuses.
    let again = Say {
        allowed: &["Bash", "Read"],
        env: &env,
        ..turn("claude", &[])
    };
    assert_eq!(
        crate::chat_resident::started_as(&again),
        crate::chat_resident::started_as(&routine_turn),
        "one routine's process serves its next turn"
    );
    // And the person's turns keep theirs: an unrestricted process still
    // matches an unrestricted turn, as it always did.
    assert_eq!(
        crate::chat_resident::started_as(&turn("claude", &[])),
        crate::chat_resident::started_as(&person),
        "a person's turn still reuses a person's process"
    );
}
