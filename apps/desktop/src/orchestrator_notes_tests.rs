use super::*;

fn en() -> crate::session_locale::SessionLocale {
    crate::session_locale::SessionLocale::of(devpit_core::locale::Locale::En)
}

#[test]
fn a_log_is_only_one_the_brief_names() {
    let folder = Path::new("/o");
    assert_eq!(
        log_file(folder, "sessions"),
        Some(PathBuf::from("/o/context/sessions.md"))
    );
    assert_eq!(log_file(folder, "../../.bashrc"), None);
    assert_eq!(log_file(folder, "notes/api"), None);
}

#[test]
fn an_entry_is_a_dated_bullet_with_its_lines_under_it() {
    assert_eq!(
        entry("2026-10-01", "orch-55319: handed the fix\nPR #12 open").as_deref(),
        Ok("- 2026-10-01 — orch-55319: handed the fix\n  PR #12 open\n")
    );
    assert!(entry("2026-10-01", "   ").is_err());
    assert!(entry("2026-10-01", "bad\u{1b}[2J").is_err());
}

#[test]
fn a_note_is_appended_and_what_was_there_stays() {
    let dir = tempfile::tempdir().expect("tempdir");
    note(dir.path(), "sessions", "first", Section::Log).expect("first");
    note(dir.path(), "sessions", "second", Section::Log).expect("second");
    let written = std::fs::read_to_string(dir.path().join("context/sessions.md")).expect("read");
    let lines: Vec<&str> = written.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with("— first") && lines[1].ends_with("— second"));
}

#[test]
fn the_rules_for_sessions_go_with_every_brief() {
    let text = "# Preferences\n\n- likes small commits\n\n## Rules for sessions\n\n- Never push to main.\n- Write commit messages in English.\n\n## Other\n- not this\n";
    assert_eq!(
        rules_in(text).as_deref(),
        Some("- Never push to main.\n- Write commit messages in English.")
    );
    assert_eq!(rules_in("# Preferences\n- nothing here\n"), None);
    assert_eq!(rules_in("## Rules for sessions\n\n"), None);

    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("workspace");
    std::fs::create_dir_all(folder.join("context")).expect("context");
    std::fs::write(folder.join("context/preferences.md"), text).expect("prefs");
    let brief = super::briefed(en(), &folder, "Fix the invoice total.", None, false);
    assert_eq!(
        brief,
        "Fix the invoice total.\n\n## Reporting back\n\nThe orchestrator that started you is `orchestrator-workspace`: SendMessage to that name to report back. It keeps the name when its chat restarts.\n\n## Rules for sessions\n\n- Never push to main.\n- Write commit messages in English."
    );
    // Too long already, the prompt gives up its tail to the rules, marked.
    let long = "x".repeat(7990);
    let cut = super::briefed(en(), &folder, &long, None, false);
    assert_eq!(cut.chars().count(), super::LONGEST_BRIEF);
    assert!(cut.contains("x…\n\n## Reporting back\n\n"), "{cut}");
    assert!(cut.ends_with("- Write commit messages in English."));
    // Nothing to add, a long prompt goes as it is rather than being refused.
    let bare = tempfile::tempdir().expect("bare");
    assert_eq!(
        super::briefed_on_host(bare.path(), "", &long, None).expect("briefed"),
        long
    );
}

/// A session reports to the orchestrator by a name taken from its folder, so
/// the address in a brief still reaches it after its chat restarted.
#[test]
fn a_session_is_told_the_orchestrators_lasting_name() {
    let folder = std::path::Path::new("/home/someone/.devpit/orchestrator/claude/workspace");
    assert_eq!(
        crate::orchestrator::address(folder).as_deref(),
        Some("orchestrator-workspace")
    );
    let brief = super::briefed(en(), folder, "Ship it.", None, false);
    assert!(brief.starts_with("Ship it.\n\n## Reporting back\n\n"));
    assert!(brief.contains("SendMessage to that name"));
    assert!(brief.contains("`orchestrator-workspace`"));
    // Nothing to brief, nothing added.
    assert_eq!(super::briefed(en(), folder, "  ", None, false), "  ");
}

/// How an orchestrator's preferences read today: the rules in the middle,
/// the person's own notes after them, and the log at the end.
const REORGANISED: &str = "# Preferences

## Rules for sessions
- Helper scripts only on the local machine, never in `/tmp`.
- Commit messages in English, with no attribution trailers.

## Orchestrator (not for the sessions)
- 2026-10-22 — No drafts the person did not ask for.

## Access (no secrets)
- **DNS provider:** reached through the connector, never by hand.

## Per project
- **billing:** one subject at a time.

## Register (devpit_log entries land here; not for the sessions)
- 2026-11-04 — the release goes out in one piece.
";

/// How it read before: the rules last, so every entry logged after them
/// went with every brief.
const RULES_LAST: &str = "# Preferences

## Orchestrator (not for the sessions)
- 2026-10-22 — No drafts the person did not ask for.

## Rules for sessions
- Helper scripts only on the local machine, never in `/tmp`.
- Commit messages in English, with no attribution trailers.
";

const BILLING: ProjectName<'static> = ProjectName {
    id: "prj_billing",
    name: "billing",
};

fn preferences_in(text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("workspace");
    std::fs::create_dir_all(folder.join("context")).expect("context");
    std::fs::write(folder.join("context/preferences.md"), text).expect("prefs");
    (dir, folder)
}

fn preferences(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("context/preferences.md")).expect("read")
}

#[test]
fn a_preference_logged_after_the_rules_stays_out_of_them() {
    let (_dir, folder) = preferences_in(RULES_LAST);
    let rules = rules_in(RULES_LAST);
    note(&folder, "preferences", "likes short reports", Section::Log).expect("note");
    let written = preferences(&folder);
    assert_eq!(rules_in(&written), rules);
    assert!(written.starts_with(RULES_LAST));
    assert!(written.contains("trailers.\n\n## Log\n\n- "));
    assert!(written.trim_end().ends_with("— likes short reports"));
    // The next one goes to the same log, under no second heading.
    note(
        &folder,
        "preferences",
        "reads the board first",
        Section::Log,
    )
    .expect("again");
    let again = preferences(&folder);
    assert_eq!(again.matches("## Log").count(), 1);
    assert_eq!(rules_in(&again), rules);
}

#[test]
fn a_preference_logged_after_other_notes_is_appended_as_before() {
    let (_dir, folder) = preferences_in(REORGANISED);
    let wrote = note(&folder, "preferences", "likes short reports", Section::Log).expect("note");
    assert_eq!(preferences(&folder), format!("{REORGANISED}{wrote}"));
}

#[test]
fn a_rule_is_written_under_the_rules_only_when_asked() {
    let (_dir, folder) = preferences_in(REORGANISED);
    note(
        &folder,
        "preferences",
        "Never push to main.",
        Section::Rules,
    )
    .expect("rule");
    let rules = rules_in(&preferences(&folder)).expect("rules");
    assert!(rules.starts_with("- Helper scripts only"));
    assert!(rules.ends_with("— Never push to main."));
    assert!(preferences(&folder).contains("trailers.\n- "));
    assert!(preferences(&folder).contains("Never push to main.\n\n## Orchestrator"));
}

#[test]
fn a_projects_rule_goes_to_that_projects_section() {
    let (_dir, folder) = preferences_in(REORGANISED);
    note(
        &folder,
        "preferences",
        "Deploy only after the gate.",
        Section::Project(BILLING),
    )
    .expect("first");
    let written = preferences(&folder);
    assert!(written.starts_with(REORGANISED));
    assert!(written.contains("\n\n## Rules for sessions: billing\n\n- "));
    note(
        &folder,
        "preferences",
        "Ask before a migration.",
        Section::Project(BILLING),
    )
    .expect("second");
    let again = preferences(&folder);
    assert_eq!(again.matches("## Rules for sessions: billing").count(), 1);
    assert_eq!(rules_in(&again), rules_in(REORGANISED));
    // A section named by the project's id is the same project's.
    let by_id = REORGANISED.replace("## Per project", "## Rules for sessions: prj_billing");
    let (_other, folder) = preferences_in(&by_id);
    note(
        &folder,
        "preferences",
        "Ask before a migration.",
        Section::Project(BILLING),
    )
    .expect("by id");
    let written = preferences(&folder);
    assert!(!written.contains("## Rules for sessions: billing"));
    assert!(written.contains("one subject at a time.\n- "));
}

#[test]
fn the_sessions_log_takes_no_section() {
    let dir = tempfile::tempdir().expect("dir");
    assert!(note(dir.path(), "sessions", "x", Section::Rules).is_err());
    assert!(note(dir.path(), "sessions", "x", Section::Project(BILLING)).is_err());
}

const REPORTING: &str = "## Reporting back\n\nThe orchestrator that started you is `orchestrator-workspace`: SendMessage to that name to report back. It keeps the name when its chat restarts.";
const GENERAL: &str = "## Rules for sessions\n\n- Helper scripts only on the local machine, never in `/tmp`.\n- Commit messages in English, with no attribution trailers.";

#[test]
fn the_brief_takes_the_rules_up_to_the_next_heading() {
    for text in [REORGANISED, RULES_LAST] {
        let (_dir, folder) = preferences_in(text);
        assert_eq!(
            briefed(en(), &folder, "Go.", Some(BILLING), false),
            format!("Go.\n\n{REPORTING}\n\n{GENERAL}")
        );
    }
    // What was logged after the rules last stays out of the brief.
    let (_dir, folder) = preferences_in(RULES_LAST);
    note(
        &folder,
        "preferences",
        "the AWS account is the shared one",
        Section::Log,
    )
    .expect("note");
    assert_eq!(
        briefed(en(), &folder, "Go.", Some(BILLING), false),
        format!("Go.\n\n{REPORTING}\n\n{GENERAL}")
    );
}

#[test]
fn a_session_gets_its_own_projects_rules_and_no_one_elses() {
    let text = format!(
        "{RULES_LAST}\n## Rules for sessions: billing\n- Deploy only after the gate.\n\n## Rules for sessions: shop, prj_billing\n- Ask before a migration.\n\n## Rules for sessions: shop\n- The shop's DNS is the person's.\n"
    );
    let (_dir, folder) = preferences_in(&text);
    let billing = briefed(en(), &folder, "Go.", Some(BILLING), false);
    assert_eq!(
        billing,
        format!("Go.\n\n{REPORTING}\n\n{GENERAL}\n\n## Rules for sessions: billing\n\n- Deploy only after the gate.\n\n- Ask before a migration.")
    );
    let shop = ProjectName {
        id: "prj_shop",
        name: "Shop",
    };
    let other = briefed(en(), &folder, "Go.", Some(shop), false);
    assert!(!other.contains("Deploy only after the gate."));
    assert!(other.ends_with("## Rules for sessions: Shop\n\n- Ask before a migration.\n\n- The shop's DNS is the person's."));
    // Rules of a project and none general: the project's alone.
    let (_only, folder) =
        preferences_in("## Rules for sessions: billing\n- Deploy only after the gate.\n");
    assert_eq!(
        briefed(en(), &folder, "Go.", Some(BILLING), false),
        format!(
            "Go.\n\n{REPORTING}\n\n## Rules for sessions: billing\n\n- Deploy only after the gate."
        )
    );
    assert_eq!(
        briefed(en(), &folder, "Go.", None, false),
        format!("Go.\n\n{REPORTING}")
    );
}

/// A session on a CLI without SendMessage is told devpit's own tool instead.
#[test]
fn a_session_without_send_message_reports_through_devpit() {
    let claude = super::report_line(en(), "orchestrator-work", true);
    assert!(
        claude.contains("SendMessage to that name to report back"),
        "{claude}"
    );
    let other = super::report_line(en(), "orchestrator-work", false);
    assert!(other.contains("`orchestrator-work`: message it with devpit_session_message, `to` left out, to report back"), "{other}");
    assert!(!other.contains("SendMessage"), "{other}");
}

fn pt() -> crate::session_locale::SessionLocale {
    crate::session_locale::SessionLocale::of(devpit_core::locale::Locale::PtBr)
}

/// The brief is the session's, not the process's: the global locale says
/// English here and the session was born in Portuguese.
#[test]
fn a_portuguese_session_is_briefed_in_portuguese_whatever_the_process_says() {
    let _turn = crate::locale_turn::settled(devpit_core::locale::Locale::En);
    let folder = std::path::Path::new("/home/someone/.devpit/orchestrator/claude/workspace");
    let brief = super::briefed(pt(), folder, "Ship it.", None, false);
    assert!(
        brief.starts_with("Ship it.\n\n## Reportar de volta\n\n"),
        "{brief}"
    );
    assert!(brief.contains("`orchestrator-workspace`"));
    assert!(brief.contains("SendMessage"));
    assert!(!brief.contains("Reporting back"));
    let bus = super::report_line(pt(), "orchestrator-work", false);
    assert!(bus.contains("devpit_session_message"), "{bus}");
    assert!(!bus.contains("report back"), "{bus}");
}

/// The heading the parser reads is the same in every language, and a long
/// Portuguese brief keeps the address and the rules whole inside the ceiling.
#[test]
fn a_long_portuguese_brief_keeps_the_address_and_the_rules_whole() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    let rule = "- Nunca envie direto para a main sem revisão.\n";
    let rules: String = rule.repeat(3_000 / rule.chars().count());
    std::fs::write(
        folder.join("context/preferences.md"),
        format!("## Rules for sessions\n\n{rules}"),
    )
    .expect("write");
    let prompt = "Corrija o total da fatura. ".repeat(150);
    let brief = super::briefed(pt(), &folder, &prompt, None, false);
    assert!(
        brief.chars().count() <= super::LONGEST_BRIEF,
        "{}",
        brief.chars().count()
    );
    assert!(brief.contains("`orchestrator-workspace`"));
    assert!(brief.contains("\n\n## Rules for sessions\n\n"));
    assert!(brief.ends_with(rules.trim()), "the rules were cut");

    // Past the ceiling the prompt is cut, never the address or the rules.
    let huge = "x".repeat(7_500);
    let tight = super::briefed(pt(), &folder, &huge, None, false);
    assert!(tight.chars().count() <= super::LONGEST_BRIEF);
    assert!(tight.contains("`orchestrator-workspace`"));
    assert!(tight.ends_with(rules.trim()), "the rules were cut");
    assert!(tight.contains("x…\n\n## "), "the cut prompt is not marked");
}

/// Past six thousand characters of rules the brief keeps them whole — the
/// prohibition the project's own end with included — and the prompt gives up
/// its tail instead. Each block is checked under its own heading, so one
/// missing is a missing block, not a filler shared with the other.
#[test]
fn rules_past_six_thousand_characters_go_whole() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    let general =
        "- GENERAL-ONLY: keep every commit one theme, its message in English.\n".repeat(48);
    let ban = "- NUNCA FAÇA DEPLOY SEM APROVAÇÃO EXPLÍCITA.";
    let own = format!(
        "{}{ban}\n",
        "- OWN-ONLY: deploy needs the person's yes in this session.\n".repeat(48)
    );
    std::fs::write(
        folder.join("context/preferences.md"),
        format!("## Rules for sessions\n\n{general}\n## Rules for sessions: billing\n\n{own}"),
    )
    .expect("prefs");
    let prompt = "x".repeat(7_500);
    for locale in [en(), pt()] {
        let brief = briefed(locale, &folder, &prompt, Some(BILLING), false);
        assert!(
            brief.chars().count() <= LONGEST_BRIEF,
            "{}",
            brief.chars().count()
        );
        assert!(brief.contains("`orchestrator-workspace`"), "{brief}");
        assert!(
            brief.contains(&format!("\n\n## Rules for sessions\n\n{}", general.trim())),
            "the general rules were cut: {brief}"
        );
        assert!(
            brief.ends_with(&format!(
                "\n\n## Rules for sessions: billing\n\n{}",
                own.trim()
            )),
            "the project's rules were cut: {brief}"
        );
        assert!(
            !brief.contains("OWN-ONLY:\n- G"),
            "the blocks ran together: {brief}"
        );
        let said = brief.split("\n\n## ").next().expect("a heading follows");
        assert!(said.ends_with('…'), "the cut prompt is not marked: {said}");
        assert!(
            said.chars().count() >= LEAST_PROMPT,
            "{}",
            said.chars().count()
        );
    }
}

/// Rules no brief can hold are never cut to fit: the brief says where they
/// are — citing the headings exactly as the file writes them, the lines the
/// parser matched, general first — and it tells the session to read them
/// before anything else it does.
#[test]
fn rules_no_brief_holds_say_where_they_are_as_the_file_heads_them() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    // The project is billing of id prj_billing, and the file heads its
    // rules by id and by a list — never by the name.
    let held = "- This line says NEVER-IN-A-BRIEF and stays in the file.\n";
    std::fs::write(
        folder.join("context/preferences.md"),
        format!(
            "## Rules for sessions\n\n{}\n## Rules for sessions: prj_billing\n\n{}\n## Rules for sessions: shop, prj_billing\n\n{}",
            held.repeat(62),
            held.repeat(62),
            held.repeat(62)
        ),
    )
    .expect("prefs");
    let prompt = "z".repeat(7_800);
    let at = folder.join("context/preferences.md");
    let check = |locale, read_first: &str, under: &str| {
        let brief = briefed(locale, &folder, &prompt, Some(BILLING), false);
        assert!(
            brief.chars().count() <= LONGEST_BRIEF,
            "{}",
            brief.chars().count()
        );
        assert!(brief.contains("`orchestrator-workspace`"), "{brief}");
        assert!(
            brief.contains(&at.display().to_string()),
            "the brief does not say where the rules are: {brief}"
        );
        assert!(
            brief.contains(read_first),
            "the brief does not say to read them before anything else: {brief}"
        );
        assert!(
            brief.contains(&format!(
                "{under}`## Rules for sessions`, `## Rules for sessions: prj_billing`, `## Rules for sessions: shop, prj_billing`."
            )),
            "the headings are not cited as written: {brief}"
        );
        assert!(
            !brief.contains("`## Rules for sessions: billing`"),
            "the brief cites a heading the file does not hold: {brief}"
        );
        assert!(
            !brief.contains("NEVER-IN-A-BRIEF"),
            "a rule was cut into the brief: {brief}"
        );
        assert_eq!(brief.matches("\n\n## Rules for sessions\n\n").count(), 1);
        let said = brief.split("\n\n## ").next().expect("a heading follows");
        assert!(said.ends_with('…'), "the cut prompt is not marked: {said}");
        assert!(
            said.chars().count() >= LEAST_PROMPT,
            "{}",
            said.chars().count()
        );
    };
    check(en(), "before anything else, read `", "under ");
    check(pt(), "antes de qualquer coisa, leia `", "em ");
    // Project rules alone past the whole ceiling: cited alone, for no
    // general rules were read — and still never cut into the brief.
    std::fs::write(
        folder.join("context/preferences.md"),
        format!("## Rules for sessions: prj_billing\n\n{}", held.repeat(145)),
    )
    .expect("prefs");
    let brief = briefed(en(), &folder, &prompt, Some(BILLING), false);
    assert!(
        brief.chars().count() <= LONGEST_BRIEF,
        "{}",
        brief.chars().count()
    );
    assert!(
        brief.contains("under `## Rules for sessions: prj_billing`."),
        "{brief}"
    );
    assert!(
        !brief.contains("`## Rules for sessions`,") && !brief.contains("`## Rules for sessions`."),
        "a heading no section holds is cited: {brief}"
    );
    assert!(
        !brief.contains("NEVER-IN-A-BRIEF"),
        "a rule was cut into the brief: {brief}"
    );
}

/// More matched sections than any notice could cite: the headings alone add
/// up past the whole brief, and a citation cut mid-heading is a reference
/// lost. The notice takes its bounded shape, which names no heading and
/// sends the session to the file itself — every `## Rules for sessions`
/// section, the general one and this project's own, the project named by
/// name and id. Both languages, and every guarantee kept: the brief under
/// the ceiling, the notice whole, the path and the address in, the task
/// whole.
#[test]
fn too_many_sections_to_cite_send_the_session_to_the_file_itself() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    let held = "- Keep every commit to one theme and use English in all descriptions.\n";
    let mut prefs = String::new();
    for nth in 0..110 {
        prefs.push_str(&format!(
            "## Rules for sessions: prj_billing, unrelated-project-with-a-really-long-label-{nth:03}\n\n{held}\n"
        ));
    }
    prefs.push_str("## Rules for sessions: billing\n\n- Never deploy without approval.\n");
    std::fs::write(folder.join("context/preferences.md"), prefs).expect("prefs");
    let at = folder.join("context/preferences.md");
    for locale in [en(), pt()] {
        let brief = briefed(locale, &folder, "Go.", Some(BILLING), false);
        assert!(
            brief.chars().count() <= LONGEST_BRIEF,
            "{}",
            brief.chars().count()
        );
        assert!(
            brief.starts_with("Go.\n\n## "),
            "the task is not whole and first: {brief}"
        );
        assert!(brief.contains("`orchestrator-workspace`"), "{brief}");
        assert!(
            brief.contains(&at.display().to_string()),
            "the brief does not say where the rules are: {brief}"
        );
        // The bounded shape names no heading — and with a task this short
        // nothing anywhere is cut, so no mark of a cut can be in the brief.
        assert!(
            !brief.contains("unrelated-project"),
            "a heading is cited: {brief}"
        );
        assert!(!brief.contains('…'), "something was cut to fit: {brief}");
        assert!(
            brief.ends_with(&format!("\"{}\" (id `{}`).", BILLING.name, BILLING.id)),
            "the notice does not end whole, naming the project: {brief}"
        );
        // A long task keeps its floor, cut and marked.
        let long = briefed(locale, &folder, &"z".repeat(7_500), Some(BILLING), false);
        assert!(
            long.chars().count() <= LONGEST_BRIEF,
            "{}",
            long.chars().count()
        );
        let said = long.split("\n\n## ").next().expect("a heading follows");
        assert!(said.ends_with('…'), "the cut task is not marked: {said}");
        assert!(
            said.chars().count() >= LEAST_PROMPT,
            "{}",
            said.chars().count()
        );
        assert!(long.contains(&at.display().to_string()), "{long}");
    }
}

/// One matched heading can be longer than the whole brief: citing it as the
/// file writes it cannot fit either, and the notice used to end cut
/// mid-heading. The bounded shape carries no heading at all, so it holds
/// here too — both languages, task whole, notice whole.
#[test]
fn a_heading_too_long_to_cite_leaves_a_notice_that_names_no_heading() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    let heading = format!(
        "## Rules for sessions: {}prj_billing",
        "other, ".repeat(1_300)
    );
    std::fs::write(
        folder.join("context/preferences.md"),
        format!(
            "{heading}\n\n{}\n\n## Rules for sessions: prj_billing\n\n- Never deploy without approval.",
            "o".repeat(7_100)
        ),
    )
    .expect("prefs");
    let at = folder.join("context/preferences.md");
    for locale in [en(), pt()] {
        let brief = briefed(locale, &folder, "Go.", Some(BILLING), false);
        assert!(
            brief.chars().count() <= LONGEST_BRIEF,
            "{}",
            brief.chars().count()
        );
        assert!(
            brief.starts_with("Go.\n\n## "),
            "the task is not whole and first: {brief}"
        );
        assert!(brief.contains("`orchestrator-workspace`"), "{brief}");
        assert!(
            brief.contains(&at.display().to_string()),
            "the brief does not say where the rules are: {brief}"
        );
        assert!(
            !brief.contains("other, other"),
            "the long heading is cited, cut or whole: {brief}"
        );
        assert!(!brief.contains('…'), "something was cut to fit: {brief}");
        let long = briefed(locale, &folder, &"z".repeat(7_500), Some(BILLING), false);
        assert!(
            long.chars().count() <= LONGEST_BRIEF,
            "{}",
            long.chars().count()
        );
        let said = long.split("\n\n## ").next().expect("a heading follows");
        assert!(said.ends_with('…'), "the cut task is not marked: {said}");
        assert!(
            said.chars().count() >= LEAST_PROMPT,
            "{}",
            said.chars().count()
        );
    }
}

/// The bounded notice names the project exactly as the person wrote it: a
/// section headed by that name alone is still one the session can find. A
/// backtick stays a backtick, and a line break is written out rather than
/// made, so the notice keeps its own shape.
#[test]
fn the_bounded_notice_names_the_project_as_the_person_wrote_it() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    // The long section names the project by id among many; the last one by
    // its name alone, backtick and all.
    let heading = format!(
        "## Rules for sessions: {}prj_billing",
        "other, ".repeat(1_300)
    );
    std::fs::write(
        folder.join("context/preferences.md"),
        format!(
            "{heading}\n\n{}\n\n## Rules for sessions: bill`ing\n\n- Never deploy without approval.",
            "o".repeat(7_100)
        ),
    )
    .expect("prefs");
    let ticked = ProjectName {
        id: "prj_billing",
        name: "bill`ing",
    };
    let brief = briefed(en(), &folder, "Go.", Some(ticked), false);
    assert!(
        brief.ends_with(
            "the general one and every one that names this project, \
             \"bill`ing\" (id `prj_billing`)."
        ),
        "{brief}"
    );
    assert!(!brief.contains("Never deploy"), "{brief}");

    // A line break in the name is written, never made.
    let broken = ProjectName {
        id: "prj_billing",
        name: "bill`ing\nwith a break",
    };
    let brief = briefed(en(), &folder, "Go.", Some(broken), false);
    assert!(
        brief.ends_with("\"bill`ing\\nwith a break\" (id `prj_billing`)."),
        "{brief}"
    );
}

/// A notice whose citations would fit the brief itself but leave the task
/// less than its floor gives way to the bounded shape all the same: the
/// task keeps [`LEAST_PROMPT`] characters of itself, which the citations
/// would have taken.
#[test]
fn a_notice_that_fits_but_starves_the_task_gives_way_to_the_bounded_one() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    // One heading near seven thousand characters: citing it would leave the
    // brief room to spare and the task far short of its floor.
    let heading = format!(
        "## Rules for sessions: {}prj_billing",
        "other, ".repeat(980)
    );
    std::fs::write(
        folder.join("context/preferences.md"),
        format!(
            "{heading}\n\n{}\n\n## Rules for sessions: prj_billing\n\n- Never deploy without approval.",
            "o".repeat(7_100)
        ),
    )
    .expect("prefs");
    for locale in [en(), pt()] {
        let brief = briefed(locale, &folder, &"z".repeat(7_500), Some(BILLING), false);
        assert!(
            brief.chars().count() <= LONGEST_BRIEF,
            "{}",
            brief.chars().count()
        );
        let said = brief.split("\n\n## ").next().expect("a heading follows");
        assert!(said.ends_with('…'), "the cut task is not marked: {said}");
        assert!(
            said.chars().count() >= LEAST_PROMPT,
            "the citations starved the task: {}",
            said.chars().count()
        );
        assert!(
            !brief.contains("other, other"),
            "the long heading is cited: {brief}"
        );
    }
}

/// A blank task opens nothing: it goes back exactly as it came, without the
/// mark of a cut, so the opening still sees it blank and refuses — and with
/// nothing to add, a prompt past the ceiling goes as it is too, whole.
#[test]
fn a_blank_task_goes_back_as_it_came_and_takes_no_mark_of_a_cut() {
    let (_dir, folder) = preferences_in(RULES_LAST);
    let blank = " ".repeat(8_001);
    assert_eq!(briefed(en(), &folder, &blank, Some(BILLING), false), blank);
    assert_eq!(briefed(pt(), &folder, &blank, None, false), blank);
    // Nothing to carry — no address, no rules, an empty preamble — and the
    // prompt goes whole, past the ceiling and all.
    let bare = tempfile::tempdir().expect("bare");
    let long = "x".repeat(8_500);
    assert_eq!(
        super::briefed_on_host(bare.path(), "", &long, None).expect("briefed"),
        long
    );
    assert_eq!(brief_from(&long, None, Vec::new()), long);
}

/// Near the ceiling the rules still go whole, down to the prohibition they
/// end with: the prompt gives up its tail, with a mark that it did.
#[test]
fn near_the_ceiling_the_rules_go_whole_and_the_prompt_is_cut() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    let ban = "- NUNCA FAÇA DEPLOY SEM APROVAÇÃO EXPLÍCITA.";
    let rules = format!(
        "{}{ban}",
        "- Commit messages in English, with no trailers.\n".repeat(20)
    );
    std::fs::write(
        folder.join("context/preferences.md"),
        format!("## Rules for sessions\n\n{rules}\n"),
    )
    .expect("write");
    let prompt = "y".repeat(7_500);
    for locale in [pt(), en()] {
        let brief = super::briefed(locale, &folder, &prompt, None, false);
        assert!(
            brief.chars().count() <= super::LONGEST_BRIEF,
            "{}",
            brief.chars().count()
        );
        assert!(brief.contains("`orchestrator-workspace`"), "{brief}");
        assert!(brief.ends_with(&format!("\n\n## Rules for sessions\n\n{rules}")));
        assert!(brief.contains("y…\n\n## "), "the cut prompt is not marked");
    }
}

/// A session on a host cannot read the preferences: rules no brief holds
/// refuse it, saying how much they are and how much fits — rules past the
/// whole ceiling alone among them — and rules a brief holds go in it whole.
#[test]
fn a_host_session_is_refused_rules_no_brief_holds() {
    let (_dir, folder) = preferences_in(&format!(
        "## Rules for sessions\n\n{}\n## Rules for sessions: billing\n\n{}",
        "- This line says NEVER-IN-A-BRIEF and stays in the file.\n".repeat(62),
        "- This line says NEVER-IN-A-BRIEF and stays in the file.\n".repeat(62)
    ));
    // The refusal is devpit's own telling of it, in English whatever the
    // session's language: the host's brief carries none of its own.
    let refused = super::briefed_on_host(&folder, "", "Go.", Some(BILLING)).expect_err("refused");
    let room = LONGEST_BRIEF - LEAST_PROMPT;
    let sizes: Vec<usize> = refused
        .split(|one: char| !one.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .filter_map(|run| run.parse().ok())
        .collect();
    assert!(sizes.contains(&room), "{refused}");
    assert!(
        sizes.iter().any(|size| *size > room),
        "how much the rules are is not said: {refused}"
    );
    assert!(refused.contains("preferences.md"), "{refused}");
    assert!(refused.contains("shorten"), "{refused}");
    // A preamble takes its share of the room before the rules are counted,
    // the paragraph between it and the task along with it.
    let preamble = "p".repeat(1_500);
    let refused =
        super::briefed_on_host(&folder, &preamble, "Go.", Some(BILLING)).expect_err("refused");
    let room = LONGEST_BRIEF - LEAST_PROMPT - (preamble.chars().count() + 2);
    let sizes: Vec<usize> = refused
        .split(|one: char| !one.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .filter_map(|run| run.parse().ok())
        .collect();
    assert!(sizes.contains(&room), "{refused}");
    // Rules past the whole ceiling alone: refused the same, never cut.
    let (_alone, folder) = preferences_in(&format!(
        "## Rules for sessions: billing\n\n{}",
        "- This line says NEVER-IN-A-BRIEF and stays in the file.\n".repeat(145)
    ));
    super::briefed_on_host(&folder, "", "Go.", Some(BILLING)).expect_err("refused alone");
    let (_small, folder) = preferences_in(&format!(
        "{RULES_LAST}\n## Rules for sessions: billing\n- Deploy only after the gate.\n"
    ));
    assert_eq!(
        super::briefed_on_host(&folder, "", "Go.", Some(BILLING)).expect("briefed"),
        format!(
            "Go.\n\n{GENERAL}\n\n## Rules for sessions: billing\n\n- Deploy only after the gate."
        )
    );
}

/// The preamble a session on a host is told first — production's gate among
/// it — never gives way: it goes whole, the task gives up its tail marked,
/// and the rules follow whole after both.
#[test]
fn a_host_brief_carries_its_preamble_whole_and_cuts_the_task() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("orchestrator/claude/workspace");
    std::fs::create_dir_all(folder.join("context")).expect("dirs");
    let rules = "- This line says RULES-END-MARK and stays in the file.\n".repeat(70);
    std::fs::write(
        folder.join("context/preferences.md"),
        format!("## Rules for sessions\n\n{rules}"),
    )
    .expect("prefs");
    let preamble = format!(
        "NOTHING-DESTRUCTIVE-HERE{}EXPLICIT-YES-HERE",
        "p".repeat(1_400)
    );
    let task = "z".repeat(7_500);
    let brief = super::briefed_on_host(&folder, &preamble, &task, None).expect("briefed");
    assert_eq!(
        brief.chars().count(),
        LONGEST_BRIEF,
        "{}",
        brief.chars().count()
    );
    assert!(
        brief.starts_with(&preamble),
        "the preamble was cut: {brief}"
    );
    assert!(brief.contains("z…\n\n## Rules for sessions\n\n"), "{brief}");
    assert!(
        brief.ends_with(&format!("## Rules for sessions\n\n{}", rules.trim())),
        "the rules were cut: {brief}"
    );
    // One rule more and the same brief refuses: the preamble's share is
    // counted before the rules'.
    let over = "- This line says RULES-END-MARK and stays in the file.\n".repeat(110);
    std::fs::write(
        folder.join("context/preferences.md"),
        format!("## Rules for sessions\n\n{over}"),
    )
    .expect("prefs");
    let refused = super::briefed_on_host(&folder, &preamble, &task, None).expect_err("refused");
    let room = LONGEST_BRIEF - LEAST_PROMPT - (preamble.chars().count() + 2);
    let sizes: Vec<usize> = refused
        .split(|one: char| !one.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .filter_map(|run| run.parse().ok())
        .collect();
    assert!(sizes.contains(&room), "{refused}");
    assert!(
        sizes.iter().any(|size| *size > room),
        "how much the rules are is not said: {refused}"
    );
}

/// Nothing takes a brief past its ceiling: what cannot fit is cut and
/// marked, as a task's tail is — even a block that never gives way, for a
/// path longer than any filesystem gives is all that can reach this.
#[test]
fn nothing_takes_a_brief_past_its_ceiling() {
    let fits = "x".repeat(LONGEST_BRIEF);
    assert_eq!(under_the_ceiling(fits.clone()), fits);
    let past = "á".repeat(LONGEST_BRIEF + 500);
    let brief = under_the_ceiling(past);
    assert_eq!(brief.chars().count(), LONGEST_BRIEF);
    assert!(brief.ends_with('…'));
    // The whole way there: a preamble past the ceiling holds it, task or
    // not, without a subtraction going below zero.
    let huge = "p".repeat(LONGEST_BRIEF + 500);
    let brief = brief_from("Do the work.", Some(&huge), Vec::new());
    assert_eq!(
        brief.chars().count(),
        LONGEST_BRIEF,
        "{}",
        brief.chars().count()
    );
    assert!(brief.ends_with('…'));
}
