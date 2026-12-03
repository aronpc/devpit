use super::{brief, free_folder, may_orchestrate, seed, seed_all, slug, speaks_as, written_in};

fn en() -> crate::session_locale::SessionLocale {
    crate::session_locale::SessionLocale::of(devpit_core::locale::Locale::En)
}

fn pt_br() -> crate::session_locale::SessionLocale {
    crate::session_locale::SessionLocale::of(devpit_core::locale::Locale::PtBr)
}

#[test]
fn a_new_orchestrator_starts_with_its_brief_and_folders() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("orchestrator").join("claude2");
    seed(&folder, en()).expect("seeded");
    let mine = std::fs::read_to_string(folder.join("CLAUDE.md")).expect("claude.md");
    assert!(
        mine.contains("@.devpit/orchestrator.md"),
        "CLAUDE.md does not import devpit's brief"
    );
    let brief = std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief");
    assert!(brief.contains("Never move a card into a lane that runs a step"));
    // The person answers a waiting session; the orchestrator never relays it.
    assert!(brief.contains("do\n  not relay \"go on\" as a message"));
    // It drafts the person's words instead, and only their click sends them.
    assert!(brief.contains("Draft their words with `devpit_draft_reply`"));
    // Its folder is notes, organised, and never a repository.
    assert!(brief.contains("`context/projects/<project>.md`"));
    assert!(brief.contains("never initialise one or commit"));
    // Memory and the account's MCP servers, always.
    assert!(brief.contains("Use every memory tool this account has"));
    assert!(brief.contains("Use the MCP servers this account has"));
    for kept in [
        "docs",
        "artifacts",
        "context",
        "context/projects",
        "decisions",
    ] {
        assert!(folder.join(kept).is_dir(), "{kept} is missing");
    }
}

#[test]
fn opening_again_leaves_what_the_person_changed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("claude2");
    seed(&folder, en()).expect("seeded");
    std::fs::write(folder.join("CLAUDE.md"), "mine now").expect("edit");
    seed(&folder, en()).expect("seeded again");
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).expect("brief"),
        "mine now"
    );
}

#[test]
fn devpits_half_of_the_brief_follows_the_build() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("claude2");
    seed(&folder, en()).expect("seeded");
    std::fs::write(folder.join(".devpit/orchestrator.md"), "an older build's").expect("age it");
    seed(&folder, en()).expect("opened again");
    let brief = std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief");
    assert!(
        brief.contains("devpit_sessions"),
        "the brief was left as an older build wrote it"
    );
}

#[test]
fn a_second_orchestrator_of_one_name_gets_a_folder_of_its_own() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = free_folder(dir.path(), "Client work").expect("a folder");
    assert!(first.ends_with("orchestrator/client-work"));
    std::fs::create_dir_all(&first).expect("made");
    let second = free_folder(dir.path(), "Client work").expect("a folder");
    assert!(second.ends_with("orchestrator/client-work-1"));
    assert_eq!(slug("   "), "orchestrator");
}

#[test]
fn an_orchestrator_says_its_account_where_the_folder_is_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("orchestrator").join("work");
    seed(&folder, en()).expect("seeded");
    let store = devpit_core::Store::open(&dir.path().join("state.db")).expect("store");
    speaks_as(&store, &folder, "01M39W5J").expect("said");
    assert_eq!(
        devpit_core::home::orchestrator_profile(&store, &folder).as_deref(),
        Some("01M39W5J")
    );
    speaks_as(&store, &folder, "claude").expect("changed");
    assert_eq!(
        devpit_core::home::orchestrator_profile(&store, &folder).as_deref(),
        Some("claude")
    );
    // Notes, not a repository: nothing to push them to.
    assert!(!folder.join(".git").exists());
}

/// The brief names the build that wrote it, so which one an orchestrator is
/// reading is one look at the file.
#[test]
fn the_brief_says_which_build_wrote_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("claude2");
    seed(&folder, en()).expect("seeded");
    let written = std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief");
    assert_eq!(written, brief(en()));
    assert!(written.starts_with(&format!(
        "<!-- written by devpit {} -->\n# Orchestrator",
        env!("CARGO_PKG_VERSION")
    )));
}

/// Starting the app brings every orchestrator's brief up to this build, the
/// ones nobody opens included, and leaves the person's half and every other
/// project alone.
#[test]
fn starting_brings_every_orchestrator_brief_up_to_this_build() {
    // The briefs are written in the process's language: hold it English.
    let _turn = crate::locale_turn::settled(devpit_core::locale::Locale::En);
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let store = devpit_core::Store::open(&root.join("state.db")).expect("store");

    let mut folders = Vec::new();
    for name in ["work", "home"] {
        let folder = root.join("orchestrator").join(name);
        seed(&folder, en()).expect("seeded");
        speaks_as(&store, &folder, "claude").expect("account");
        store.add_project(&folder, None).expect("project");
        std::fs::write(folder.join(".devpit/orchestrator.md"), "an older build's").expect("age it");
        std::fs::write(folder.join("CLAUDE.md"), "mine").expect("edit");
        folders.push(folder);
    }
    let project = root.join("notes").join("api");
    std::fs::create_dir_all(project.join(".devpit")).expect("project");
    std::fs::write(project.join(".devpit/orchestrator.md"), "not ours").expect("write");
    store.add_project(&project, None).expect("project");

    assert!(seed_all(&store, root).is_empty());
    for folder in &folders {
        let written =
            std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief");
        assert_eq!(written, brief(en()), "{}", folder.display());
        assert_eq!(
            std::fs::read_to_string(folder.join("CLAUDE.md")).expect("mine"),
            "mine"
        );
    }
    assert_eq!(
        std::fs::read_to_string(project.join(".devpit/orchestrator.md")).expect("theirs"),
        "not ours",
        "a project that is not an orchestrator was written into"
    );
}

/// The bus is offered beside Claude Code's own messaging, never in its place:
/// this account's sessions are still reached with SendMessage.
#[test]
fn the_brief_keeps_send_message_for_this_accounts_sessions() {
    let brief = brief(en());
    for kept in [
        "`ListAgents` finds them, `SendMessage`",
        "`notify_when_idle` tells you once",
        "Keep `SendMessage` for this account's sessions",
    ] {
        assert!(brief.contains(kept), "{kept}");
    }
    assert!(brief.contains("`devpit_session_message`"));
    assert!(brief.contains("`devpit_session_notify_idle`"));
}

fn profile(id: &str, base: &str, driver: &str, path: Option<&str>) -> devpit_rpc::Profile {
    devpit_rpc::Profile {
        id: id.to_owned(),
        label: id.to_owned(),
        command: id.to_owned(),
        driver: driver.to_owned(),
        path: path.map(str::to_owned),
        reach: devpit_rpc::Reach::Runnable,
        base: base.to_owned(),
        args: Vec::new(),
        env: Vec::new(),
        mine: true,
        models: Vec::new(),
        own_models: Vec::new(),
        offered: Vec::new(),
        efforts: Vec::new(),
        effort_default: None,
        metered: true,
        enabled: true,
    }
}

/// Any CLI devpit holds a chat with can orchestrate; a terminal-only one is
/// refused saying so, and one devpit has not read yet is still sent to Providers.
#[test]
fn an_orchestrator_runs_on_any_cli_that_holds_a_chat() {
    for (base, driver) in [
        ("claude", "claude"),
        ("codex", "codex"),
        ("opencode", "acp"),
    ] {
        let one = profile(base, base, driver, Some("/usr/bin/x"));
        assert!(may_orchestrate(&one).is_ok(), "{base} is refused");
    }
    let gemini = profile("gemini", "gemini", "", Some("/usr/bin/gemini"));
    let refused = may_orchestrate(&gemini).expect_err("gemini holds no chat");
    assert!(refused.contains("terminal only"), "{refused}");
    let unread = profile("codex2", "codex", "codex", None);
    let refused = may_orchestrate(&unread).expect_err("not read yet");
    assert!(refused.contains("Settings → Providers"), "{refused}");
}

/// Forwarding work to another orchestrator: when it is theirs to see
/// through, that nothing runs there until the person sends it, and what an
/// error asks for — the same id again.
#[test]
fn the_brief_says_how_to_forward_to_another_orchestrator() {
    let brief = brief(en());
    for kept in [
        "## Forwarding to another orchestrator",
        "another orchestrator's to see through",
        "nothing runs there until the person sends it",
        "send the same request again with the same id",
    ] {
        assert!(brief.contains(kept), "{kept}");
    }
}

/// An orchestrator on a CLI without SendMessage is pointed at the bus for
/// every session, and starts sessions on any CLI.
#[test]
fn the_brief_points_an_orchestrator_on_any_cli_at_the_bus() {
    let brief = brief(en());
    assert!(brief.contains("or every session when you run on a CLI other than Claude Code"));
    assert!(brief.contains("`devpit_session_notify_idle` for any other"));
    assert!(brief.contains("on another with\n    `profile`"));
}

/// English writes the same bytes it always did: the base text under the line
/// naming the build, byte for byte, whatever came to carry the language.
#[test]
fn english_writes_the_bytes_it_always_did() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("work");
    seed(&folder, en()).expect("seeded");
    assert_eq!(
        std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief"),
        format!(
            "<!-- written by devpit {} -->\n{}",
            env!("CARGO_PKG_VERSION"),
            include_str!("orchestrator_devpit.md")
        )
    );
}

/// English seeds the person's half with the bytes it always did: the base
/// text of `CLAUDE.md`, byte for byte, whatever came to carry the language.
#[test]
fn english_seeds_the_persons_half_with_the_bytes_it_always_did() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("work");
    seed(&folder, en()).expect("seeded");
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).expect("the person's half"),
        include_str!("orchestrator_claude.md")
    );
}

/// A folder born in Portuguese carries every brief in it — devpit's half, the
/// person's half, the assistant's — and the headings the code reads by text
/// stay the text it reads, whatever the language around them.
#[test]
fn a_folder_born_in_portuguese_gets_the_pt_br_briefs_and_keeps_the_read_headings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = devpit_core::Store::open(&dir.path().join("state.db")).expect("store");
    let folder = dir.path().join("work");
    // The store keys settings by the folder's canonical path, so the folder
    // exists before its setting is kept: on macOS the temp dir is a symlink
    // and a path that does not exist yet would be keyed by another name.
    std::fs::create_dir_all(&folder).expect("folder");
    store
        .set_orchestrator_setting(&folder, "assistant", serde_json::json!(true))
        .expect("assistant on");
    written_in(&store, &folder, pt_br()).expect("born");
    assert_eq!(
        std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief"),
        format!(
            "<!-- written by devpit {} -->\n{}",
            env!("CARGO_PKG_VERSION"),
            include_str!("orchestrator_devpit_pt_br.md")
        )
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).expect("the person's half"),
        crate::assistant::imported(include_str!("orchestrator_claude_pt_br.md"), true)
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(".devpit/assistant.md")).expect("assistant"),
        format!(
            "<!-- written by devpit {} -->\n{}",
            env!("CARGO_PKG_VERSION"),
            include_str!("assistant_devpit_pt_br.md")
        )
    );
    // What the code looks for by text is looked for in English: the pt-BR
    // brief says so, in those words.
    let brief = include_str!("orchestrator_devpit_pt_br.md");
    assert!(brief.contains("heading `## Rules for sessions`"));
    assert!(brief.contains("`## Rules for sessions: <project>`"));
}

/// The orchestrator's own text says what becomes of rules that will not fit
/// in a brief — a notice to read the file, and on a host a refused start —
/// in both languages, for both are its telling of it.
#[test]
fn the_orchestrators_text_says_what_becomes_of_rules_that_do_not_fit() {
    for (said, notice, refused) in [
        (
            include_str!("orchestrator_devpit.md"),
            "a notice to read this file",
            "refused until they are shortened",
        ),
        (
            include_str!("orchestrator_devpit_pt_br.md"),
            "um aviso para ler este arquivo",
            "recusado até que sejam encurtadas",
        ),
    ] {
        assert!(said.contains(notice), "{said}");
        assert!(said.contains(refused), "{said}");
    }
}

/// One folder is one orchestrator's, so the birth of each of its sessions
/// rewrites its files whole, in the language of the session being born. A
/// language switched in Settings never reaches under one already running: the
/// next birth is what brings it in.
#[test]
fn each_birth_rewrites_the_folder_and_a_switched_language_waits_for_the_next() {
    // It moves the process's language: no other test may read it meanwhile.
    let _turn = crate::locale_turn::settled(devpit_core::locale::Locale::En);
    let dir = tempfile::tempdir().expect("tempdir");
    let store = devpit_core::Store::open(&dir.path().join("state.db")).expect("store");
    let folder = dir.path().join("work");
    seed(&folder, en()).expect("seeded");
    store
        .set_orchestrator_setting(&folder, "assistant", serde_json::json!(true))
        .expect("assistant on");
    for file in ["orchestrator.md", "assistant.md"] {
        std::fs::write(folder.join(".devpit").join(file), "an older language's").expect("age it");
    }

    // Born in Portuguese: the folder speaks the language of the birth.
    devpit_core::locale::Locale::PtBr.set();
    let born = crate::session_locale::SessionLocale::capture();
    written_in(&store, &folder, born).expect("born");
    assert_eq!(
        std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief"),
        brief(born)
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(".devpit/assistant.md")).expect("assistant"),
        format!(
            "<!-- written by devpit {} -->\n{}",
            env!("CARGO_PKG_VERSION"),
            include_str!("assistant_devpit_pt_br.md")
        )
    );

    // The language switched in Settings with that session running: its files
    // stay as its birth wrote them.
    devpit_core::locale::Locale::En.set();
    assert_eq!(
        std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief"),
        brief(born)
    );

    // The next birth rewrites the folder again, in its own language.
    std::fs::write(
        folder.join(".devpit/orchestrator.md"),
        "an older language's",
    )
    .expect("age it");
    written_in(
        &store,
        &folder,
        crate::session_locale::SessionLocale::capture(),
    )
    .expect("born again");
    assert_eq!(
        std::fs::read_to_string(folder.join(".devpit/orchestrator.md")).expect("brief"),
        brief(en())
    );
}
