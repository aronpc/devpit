//! An orchestrator's log, written by devpit for it.
//!
//! Its brief asks it to keep `context/sessions.md` and `context/preferences.md`
//! up to date, and it did — with `echo >>` and heredocs, a hundred times a
//! week. One call does the same: a dated line, appended, nothing else touched.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use devpit_core::i18n::t_for;

use crate::session_locale::SessionLocale;

/// The logs an orchestrator keeps, by the name a call gives.
const LOGS: [&str; 2] = ["sessions", "preferences"];
/// How long one entry may be, in characters.
const LONGEST: usize = 4000;

/// The file a log name stands for, inside the orchestrator's folder. Only
/// the names above: the name comes from the agent and is never a path.
pub(crate) fn log_file(folder: &Path, log: &str) -> Option<PathBuf> {
    LOGS.contains(&log)
        .then(|| folder.join("context").join(format!("{log}.md")))
}

/// One entry as it is written: a dated bullet, its later lines indented
/// under it.
pub(crate) fn entry(day: &str, text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > LONGEST {
        return Err(format!("an entry is between 1 and {LONGEST} characters"));
    }
    if text
        .chars()
        .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
    {
        return Err("an entry cannot hold control characters".to_owned());
    }
    let body = text.lines().collect::<Vec<_>>().join("\n  ");
    Ok(format!("- {day} — {body}\n"))
}

/// A devpit project, as a rules heading names it: by id or by name.
#[derive(Clone, Copy)]
pub(crate) struct ProjectName<'a> {
    pub id: &'a str,
    pub name: &'a str,
}

/// Where in the preferences an entry goes. Only the log is written
/// unasked: the rules go with every brief, so they change when asked.
#[derive(Clone, Copy)]
pub(crate) enum Section<'a> {
    Log,
    Rules,
    Project(ProjectName<'a>),
}

/// The heading `devpit_log` keeps preferences under once the rules are last.
const LOG: &str = "## Log";

/// One read-and-write of the preferences at a time, so no entry is lost.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Appends an entry to one of the orchestrator's logs; answers what it wrote.
pub(crate) fn note(folder: &Path, log: &str, text: &str, into: Section) -> Result<String, String> {
    let file =
        log_file(folder, log).ok_or_else(|| format!("the logs are {}", LOGS.join(" and ")))?;
    if log != "preferences" && !matches!(into, Section::Log) {
        return Err("`section` and `project` are for the preferences log".to_owned());
    }
    let day = devpit_agentcli::spend_scan::day_of(devpit_core::reports::now() as i64);
    let line = entry(&day, text)?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    if log != "preferences" {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .and_then(|mut opened| opened.write_all(line.as_bytes()))
            .map_err(|err| err.to_string())?;
        return Ok(line);
    }
    let _held = WRITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let before = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.to_string()),
    };
    let after = placed(&before, &line, into);
    let fresh = file.with_extension("md.writing");
    std::fs::write(&fresh, after)
        .and_then(|()| std::fs::rename(&fresh, &file))
        .map_err(|err| err.to_string())?;
    // In view from the orchestrator's next turn. The entry is written either
    // way, and the next opening writes the copy again.
    let _ = crate::orchestrator_view::keep(folder);
    Ok(line)
}

fn is_heading(line: &str) -> bool {
    line.starts_with("## ") || line.starts_with("# ")
}

/// The preferences with `line` in its section: at the end of the first one
/// `into` names, or of a new one at the end of the file. The log takes the
/// end of the file as before, unless that is inside some rules.
fn placed(text: &str, line: &str, into: Section) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let wanted = |heading: &str| match into {
        Section::Log => heading.trim().eq_ignore_ascii_case(LOG),
        Section::Rules => rules_heading(heading) == Some(None),
        Section::Project(project) => {
            matches!(rules_heading(heading), Some(Some(label)) if names(label, project))
        }
    };
    if let Some(at) = lines.iter().position(|one| is_heading(one) && wanted(one)) {
        return inserted(&lines, at, line);
    }
    let last_is_rules = lines
        .iter()
        .rev()
        .find(|one| is_heading(one))
        .is_some_and(|heading| rules_heading(heading).is_some());
    if matches!(into, Section::Log) && !last_is_rules {
        let mut kept = text.to_owned();
        if !kept.is_empty() && !kept.ends_with('\n') {
            kept.push('\n');
        }
        return kept + line;
    }
    let heading = match into {
        Section::Log => LOG.to_owned(),
        Section::Rules => "## Rules for sessions".to_owned(),
        Section::Project(project) => format!("## Rules for sessions: {}", project.name),
    };
    let mut out = text.trim_end().to_owned();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    format!("{out}{heading}\n\n{line}")
}

/// `line` after the last line of the section headed at `at`.
fn inserted(lines: &[&str], at: usize, line: &str) -> String {
    let end = lines[at + 1..]
        .iter()
        .position(|one| is_heading(one))
        .map_or(lines.len(), |found| at + 1 + found);
    let mut last = end;
    while last > at + 1 && lines[last - 1].trim().is_empty() {
        last -= 1;
    }
    let mut out: Vec<&str> = lines[..last].to_vec();
    if last == at + 1 {
        out.push("");
    }
    out.extend(line.lines());
    if last == end && end < lines.len() {
        out.push("");
    }
    out.extend(&lines[last..]);
    out.join("\n") + "\n"
}

/// The heading in `context/preferences.md` whose lines go with every brief.
const RULES: &str = "## rules for sessions";

/// Whether `line` heads rules that go to sessions, every project's or one's.
pub(crate) fn is_rules_heading(line: &str) -> bool {
    rules_heading(line).is_some()
}

/// A rules heading: `Some(None)` for every session's, `Some(Some(label))`
/// for `## Rules for sessions: <label>`, the projects it names.
fn rules_heading(line: &str) -> Option<Option<&str>> {
    let line = line.trim();
    if !line.get(..RULES.len())?.eq_ignore_ascii_case(RULES) {
        return None;
    }
    let rest = line[RULES.len()..].trim_start();
    if rest.is_empty() {
        return Some(None);
    }
    let label = rest.strip_prefix(':')?.trim();
    (!label.is_empty()).then_some(Some(label))
}

/// Whether a heading's label names the project: its id or name, alone or in
/// a list separated by commas.
fn names(label: &str, project: ProjectName) -> bool {
    let one = |said: &str| {
        let said = said.trim();
        said == project.id || said.eq_ignore_ascii_case(project.name)
    };
    one(label) || label.split(',').any(one)
}

/// The first section under `## Rules for sessions`, its heading as the file
/// writes it and its body whole, when there is one with a body.
fn general_in(text: &str) -> Option<(String, String)> {
    let mut lines = text
        .lines()
        .skip_while(|line| rules_heading(line) != Some(None));
    let heading = lines.next()?.trim().to_owned();
    let body = lines
        .take_while(|line| !is_heading(line))
        .collect::<Vec<_>>()
        .join("\n");
    let body = body.trim();
    (!body.is_empty()).then(|| (heading, body.to_owned()))
}

/// The person's standing rules for every session the orchestrator starts:
/// the body of the first `## Rules for sessions` section in its
/// preferences, whole — a cut rule is a rule the session does not know it
/// lost. Nothing, when there is none. For the tests, and the other
/// modules' tests: the brief itself reads through [`general_in`].
#[cfg(test)]
pub(crate) fn rules_in(text: &str) -> Option<String> {
    general_in(text).map(|(_, body)| body)
}

/// Every `## Rules for sessions: <label>` section whose label names the
/// project, each heading as the file writes it and each body whole.
fn project_in(text: &str, project: ProjectName) -> Vec<(String, String)> {
    let mut found: Vec<(String, Vec<&str>)> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if is_heading(line) {
            inside = matches!(rules_heading(line), Some(Some(label)) if names(label, project));
            if inside {
                found.push((line.trim().to_owned(), Vec::new()));
            }
        } else if inside {
            if let Some((_, body)) = found.last_mut() {
                body.push(line);
            }
        }
    }
    found
        .into_iter()
        .filter_map(|(heading, body)| {
            let body = body.join("\n").trim().to_owned();
            (!body.is_empty()).then_some((heading, body))
        })
        .collect()
}

/// The longest brief a session is started with, rules included.
pub(crate) const LONGEST_BRIEF: usize = 8000;

/// Whom a session reports to: the orchestrator's own name, which outlives a
/// restart of its chat where the one the CLI makes up does not.
pub(crate) fn report_to(locale: SessionLocale, folder: &Path, by_bus: bool) -> Option<String> {
    let name = crate::orchestrator::address(folder)?;
    Some(report_line(locale, &name, !by_bus))
}

/// How a session reaches `name`: Claude Code's own SendMessage, or devpit's
/// tool for a session on a CLI without it. Said in the session's language,
/// never the process's.
pub(crate) fn report_line(locale: SessionLocale, name: &str, send_message: bool) -> String {
    let key = match send_message {
        true => "brief.reportSendMessage",
        false => "brief.reportBus",
    };
    t_for(locale.locale(), key, &[("name", name)])
}

/// A session's brief, with whom to report to, the person's standing rules
/// and those of the session's own project after it. The rules go whole or
/// the brief says where they are — never cut, for a session that lost a rule
/// to lack of room does not know it lost it. Written in the language of the
/// session being started, held from its own start.
/// A session that reports `by_bus` is one devpit keeps, with no SendMessage
/// to the orchestrator.
pub(crate) fn briefed(
    locale: SessionLocale,
    folder: &Path,
    prompt: &str,
    project: Option<ProjectName>,
    by_bus: bool,
) -> String {
    // A session here can read the file its rules live in; only one on a
    // host cannot, and only that one is refused them — so what comes out
    // of the reading is blocks to carry, never a refusal.
    let file = folder.join("context").join("preferences.md");
    let read = std::fs::read_to_string(&file).unwrap_or_default();
    let address = report_to(locale, folder, by_bus).map(|line| {
        format!(
            "\n\n## {}\n\n{line}",
            t_for(locale.locale(), "brief.reportingBack", &[])
        )
    });
    let held = address.as_ref().map_or(0, |one| one.chars().count());
    let blocks = match carried(&read, project, held) {
        Carried::Whole(blocks) => blocks,
        // The rules stay whole where they are: one cut to fit is a rule
        // the session does not know it has. The notice in their place has
        // two shapes: the headings as the file writes them, while citing
        // them still leaves the task [`LEAST_PROMPT`] — and when it does
        // not, for the headings are themselves the person's text and as
        // many as the file holds, a shape of a bounded size that names no
        // heading, for a citation cut mid-heading is a reference lost.
        Carried::TooBig { headings, .. } => {
            let notice = where_the_rules_are(locale, &file, &headings);
            if held + notice.chars().count() > LONGEST_BRIEF - LEAST_PROMPT {
                vec![where_all_the_rules_are(locale, &file, project)]
            } else {
                vec![notice]
            }
        }
    };
    brief_from(prompt, None, address.into_iter().chain(blocks).collect())
}

/// [`briefed`] for a session on a host, which nothing of devpit's reaches:
/// `preamble` — what it is told first of where it runs, production's rules
/// among it, carried whole — the person's rules, and no way of reporting
/// back it could not use. Rules that would leave the task less than its
/// floor refuse the start: a host cannot read them where they live, so
/// being pointed at them is no use. The preamble and the refusal are
/// devpit's own words, in English; the rules go as the file holds them.
pub(crate) fn briefed_on_host(
    folder: &Path,
    preamble: &str,
    prompt: &str,
    project: Option<ProjectName>,
) -> Result<String, String> {
    let file = folder.join("context").join("preferences.md");
    let read = std::fs::read_to_string(&file).unwrap_or_default();
    // The paragraph between the preamble and the task is held like the
    // preamble: it leaves with the rules' share, not the task's. An empty
    // preamble carries no paragraph.
    let held = if preamble.is_empty() {
        0
    } else {
        preamble.chars().count() + "\n\n".chars().count()
    };
    match carried(&read, project, held) {
        Carried::Whole(blocks) => Ok(brief_from(prompt.trim(), Some(preamble), blocks)),
        Carried::TooBig { rules, room, .. } => Err(format!(
            "the rules for sessions take {rules} characters and a brief on this host has room \
             for {room} of them: shorten them in context/preferences.md"
        )),
    }
}

/// What the rules read for a session come to, beside the blocks that never
/// give way — the address here, a host's preamble. The refusal is not a
/// variant on purpose: only a session on a host is refused its rules, and
/// only [`briefed_on_host`] reads `TooBig` as one; a session here is
/// pointed at where they are instead.
enum Carried {
    /// The rules blocks, whole: they left the task [`LEAST_PROMPT`] of the
    /// ceiling.
    Whole(Vec<String>),
    /// How much the rules are, how much room is left beside the blocks that
    /// never give way, and the headings as the file writes them.
    TooBig {
        rules: usize,
        room: usize,
        headings: Vec<String>,
    },
}

/// Reads the rules once and fits them: [`Carried`]. The brief's own
/// headings are the canonical ones whatever the file wrote — only the
/// pointer to the file cites the file's lines, for those are the lines the
/// session will look for.
fn carried(read: &str, project: Option<ProjectName>, held: usize) -> Carried {
    let general = general_in(read);
    let own = project.map_or_else(Vec::new, |one| project_in(read, one));
    let blocks: Vec<String> = general
        .iter()
        .map(|(_, body)| format!("\n\n## Rules for sessions\n\n{body}"))
        .chain(project.filter(|_| !own.is_empty()).map(|one| {
            format!(
                "\n\n## Rules for sessions: {}\n\n{}",
                one.name,
                own.iter()
                    .map(|(_, body)| body.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            )
        }))
        .collect();
    let rules = blocks.iter().map(|one| one.chars().count()).sum::<usize>();
    if held + rules > LONGEST_BRIEF - LEAST_PROMPT {
        // Two sections may share one heading line; the pointer cites the
        // line once, in the order the file holds them.
        let mut cited: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut headings: Vec<String> = Vec::new();
        for (heading, _) in general.iter().chain(own.iter()) {
            if cited.insert(heading.as_str()) {
                headings.push(heading.clone());
            }
        }
        return Carried::TooBig {
            rules,
            room: (LONGEST_BRIEF - LEAST_PROMPT).saturating_sub(held),
            headings,
        };
    }
    Carried::Whole(blocks)
}

/// The task between what never gives way: `preamble` before it — a host's
/// own telling of where the session runs — and the blocks after it, each
/// carrying its own "\n\n". Past the room they leave, the task gives up its
/// tail, marked with "…"; it is the only part that gives way.
fn brief_from(prompt: &str, preamble: Option<&str>, blocks: Vec<String>) -> String {
    if blocks.is_empty() && preamble.is_none_or(|one| one.trim().is_empty()) {
        // Nothing to carry: the prompt goes as it is, whole, past the
        // ceiling and all — an opening that refuses it still can.
        return prompt.to_owned();
    }
    if prompt.trim().is_empty() && preamble.is_none_or(|one| one.trim().is_empty()) {
        // A blank task opens nothing: it goes back exactly as it came,
        // without the mark of a cut, or the opening would take the mark
        // for a task and start what the person never said.
        return prompt.to_owned();
    }
    let preamble = preamble.filter(|one| !one.is_empty());
    let held = preamble.map_or(0, |one| one.chars().count())
        + blocks.iter().map(|one| one.chars().count()).sum::<usize>();
    let task = prompt.trim_end();
    // The paragraph between the preamble and the task is held too: it comes
    // out of the task's room, so the whole lands on the ceiling exactly.
    let room = LONGEST_BRIEF.saturating_sub(held).saturating_sub(
        if preamble.is_some() && !task.is_empty() {
            "\n\n".chars().count()
        } else {
            0
        },
    );
    let mut brief = String::new();
    if let Some(preamble) = preamble {
        brief.push_str(preamble);
    }
    if task.chars().count() > room {
        if !brief.is_empty() {
            brief.push_str("\n\n");
        }
        brief.extend(task.chars().take(room.saturating_sub(1)));
        brief.push('…');
    } else if !task.is_empty() {
        if !brief.is_empty() {
            brief.push_str("\n\n");
        }
        brief.push_str(task);
    }
    brief.extend(blocks);
    under_the_ceiling(brief)
}

/// A brief never passes its ceiling: what cannot fit is cut and marked, as
/// a task's tail is. The belt behind every budget above: the budgets leave
/// nothing loose of a bounded size but the absolute path the notice names
/// (a project's name beside it is a folder's name, which the filesystem
/// itself bounds), so this cut holds only for a path longer than any
/// filesystem gives.
fn under_the_ceiling(brief: String) -> String {
    if brief.chars().count() <= LONGEST_BRIEF {
        return brief;
    }
    brief.chars().take(LONGEST_BRIEF - 1).chain(['…']).collect()
}

/// What a brief says in place of rules that do not fit in it: where they
/// are, for the session to read before anything else it does. The headings
/// it cites are the ones the parser matched, as the file writes them — a
/// session sent looking for a heading that is not there finds nothing.
fn where_the_rules_are(locale: SessionLocale, file: &Path, headings: &[String]) -> String {
    let at = file.display().to_string();
    let cited = headings
        .iter()
        .map(|heading| format!("`{heading}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let said = t_for(
        locale.locale(),
        "brief.rulesInFile",
        &[("file", &at), ("headings", &cited)],
    );
    format!("\n\n## Rules for sessions\n\n{said}")
}

/// What a brief says in place of rules that do not fit when citing the
/// headings cannot fit either — too many of them, or one long enough on
/// its own: no heading is named, for one cut short of whole is a reference
/// lost. The session is sent to the file itself and told to follow every
/// section under a `## Rules for sessions` heading, the general one and
/// this project's own, the project named by name and id.
fn where_all_the_rules_are(
    locale: SessionLocale,
    file: &Path,
    project: Option<ProjectName>,
) -> String {
    let at = file.display().to_string();
    let said = match project {
        None => t_for(
            locale.locale(),
            "brief.tooManyRulesInFile",
            &[("file", &at)],
        ),
        Some(one) => {
            let named = said_project(one);
            t_for(
                locale.locale(),
                "brief.tooManyProjectRulesInFile",
                &[("file", &at), ("project", &named)],
            )
        }
    };
    format!("\n\n## Rules for sessions\n\n{said}")
}

/// The project as the bounded notice names it: its name said flat — a line
/// break or a backtick in the person's own text must not break the notice's
/// shape — beside its id, which devpit itself makes.
fn said_project(project: ProjectName) -> String {
    let flat = project
        .name
        .chars()
        .map(|one| match one {
            '`' => '\'',
            said if said.is_control() => ' ',
            said => said,
        })
        .collect::<String>();
    format!("`{flat}` (id `{}`)", project.id)
}

/// What of the task a brief keeps, however long the rules — or a host's
/// preamble — after it.
pub(crate) const LEAST_PROMPT: usize = 1000;

#[cfg(test)]
#[path = "orchestrator_notes_tests.rs"]
mod tests;
