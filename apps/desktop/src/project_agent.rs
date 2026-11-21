//! A project's own agent: one Claude Code process per project, started in the
//! project's folder when the orchestrator asks it something, and let go once
//! nobody has asked for a while.
//!
//! It answers from its memory (`project_memory`) and the code, and writes the
//! brief a card's session starts with. No card session, checkout or terminal
//! is involved. It runs in the CLI's plan mode, so it reads and never writes.
//! Woken again after idling out, it resumes the same conversation and is
//! handed its memory afresh.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devpit_agentcli::control::Running;
use devpit_agentcli::resident::{Heard, Resident};
use devpit_agentcli::talk::Say;
use devpit_core::i18n::t_for;
use devpit_core::locale::Locale;
use devpit_rpc::{ErrorCode, LessonProposals, Part, Project, ProjectAgentAnswer, RpcError};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

/// The methods answered here.
pub(crate) const METHODS: [&str; 2] = ["project_agent_ask", "project_agent_brief"];
/// What a project's own session asks with, apart from the orchestrator's.
pub(crate) const SESSION_METHODS: [&str; 2] = ["project_agent_consult", "project_agent_propose"];
/// The questions one session may ask its project's agent.
pub(crate) const QUESTIONS: u32 = 10;
/// The longest proposal a session makes: one line of the memory.
const PROPOSAL_CHARS: usize = 1000;
/// The longest plain line a proposal comes with.
const SUMMARY_CHARS: usize = 200;
/// The most proposals that wait at once, well within what the memory reads.
const PENDING: usize = 50;
/// What a brief says about the project agent starts under this heading, said
/// in the session's language.
fn nudge_heading(locale: Locale) -> String {
    format!("## {}", t_for(locale, "projectAgent.nudgeHeading", &[]))
}
/// The most files one answer is taken to cite.
const CITED: usize = 12;
/// How long an agent nobody asks keeps its process.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// Long enough for a deep read of a large project, short of forever.
const ANSWER_WITHIN: Duration = Duration::from_secs(15 * 60);
pub(crate) const NOT_STARTED: &str = "the project agent could not start";
/// Read-only whatever mode the profile's own settings choose.
const READ_ONLY: &str = "plan";
/// Plan mode keeps the profile's Bash allow rules; a deny rule wins over them.
const DENIED: [&str; 15] = [
    "Edit",
    "Write",
    "NotebookEdit",
    // Writes to the person's claude.ai account, whatever the switch says.
    "Artifact",
    "ArtifactData",
    "ArtifactComments",
    "Bash(rm *)",
    "Bash(mv *)",
    "Bash(git commit *)",
    "Bash(git push *)",
    "Bash(*>*)",
    // A session's tools: consulting itself would wait on its own turn.
    "mcp__devpit__devpit_project_agent_consult",
    "mcp__devpit__devpit_project_agent_propose",
    // It answers; it never starts a turn in another session.
    "mcp__devpit__devpit_session_message",
    "mcp__devpit__devpit_session_notify_idle",
];

/// What an agent is started with.
pub(crate) struct Wake<'a> {
    pub command: &'a str,
    pub env: &'a [(String, String)],
    pub root: &'a Path,
    pub name: &'a str,
    pub mcp_config: Option<&'a str>,
    /// The language the agent is spoken to in, held from its asker's birth.
    pub locale: crate::session_locale::SessionLocale,
}

pub(crate) struct Answer {
    pub text: String,
    /// Whether this question started its process.
    pub woke: bool,
    /// The stale entries that wake's re-check proposed to change.
    pub proposed: usize,
}

/// Every project's agent, by project id.
pub(crate) struct Agents {
    idle: Duration,
    /// How long one question may take before its asker is told so.
    within: Duration,
    all: Mutex<HashMap<String, Arc<Mutex<Agent>>>>,
    /// The questions each session asked, by session.
    spent: Mutex<HashMap<String, u32>>,
}

#[derive(Default)]
struct Agent {
    live: Option<Live>,
    session: Option<String>,
    /// Counts the questions: an idle-out sees whether another came since.
    asked: u64,
}

struct Live {
    resident: Resident,
    heard: Receiver<Heard>,
    /// What the process was born in, and is spoken to in for its life.
    locale: crate::session_locale::SessionLocale,
}

impl Default for Agents {
    fn default() -> Self {
        Self::idling_after(IDLE)
    }
}

impl Agents {
    pub(crate) fn idling_after(idle: Duration) -> Self {
        Self {
            idle,
            within: ANSWER_WITHIN,
            all: Mutex::default(),
            spent: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn answering_within(mut self, within: Duration) -> Self {
        self.within = within;
        self
    }

    /// One question, answered by `key`'s agent, started when it is not
    /// running. Questions to one agent wait their turn.
    pub(crate) fn ask(&self, key: &str, wake: &Wake, question: &str) -> Result<Answer, String> {
        let agent = self
            .all
            .lock()
            .map_err(|_| "the project agents are unavailable".to_owned())?
            .entry(key.to_owned())
            .or_default()
            .clone();
        let (answer, stamp) = {
            let mut held = agent
                .lock()
                .map_err(|_| "the project agent is unavailable".to_owned())?;
            held.asked += 1;
            (held.answer(wake, question, self.within), held.asked)
        };
        let idle = self.idle;
        std::thread::spawn(move || {
            std::thread::sleep(idle);
            if let Ok(mut held) = agent.lock() {
                if held.asked == stamp {
                    if let Some(live) = held.live.take() {
                        live.resident.close();
                    }
                }
            }
        });
        answer
    }

    /// `session`'s question to `key`'s agent, and how many of its
    /// [`QUESTIONS`] are left. One the agent could not answer is not counted.
    pub(crate) fn consult(
        &self,
        key: &str,
        session: &str,
        wake: &Wake,
        question: &str,
    ) -> Result<(Answer, u32), String> {
        let unavailable = |_| "the project agents are unavailable".to_owned();
        {
            let mut spent = self.spent.lock().map_err(unavailable)?;
            let asked = spent.entry(session.to_owned()).or_default();
            if *asked >= QUESTIONS {
                return Err(format!(
                    "this session has asked the project agent its budget of {QUESTIONS} questions: read the code, or ask the person"
                ));
            }
            *asked += 1;
        }
        let answer = self.ask(key, wake, question);
        let mut spent = self.spent.lock().map_err(unavailable)?;
        let asked = spent.entry(session.to_owned()).or_default();
        if answer.is_err() {
            *asked = asked.saturating_sub(1);
        }
        answer.map(|answer| (answer, QUESTIONS.saturating_sub(*asked)))
    }

    /// The language `key`'s agent is spoken to in: the one its live process
    /// was born in, and the settings' only for an agent still to be started.
    pub(crate) fn locale_for(&self, key: &str) -> crate::session_locale::SessionLocale {
        let agent = self.all.lock().ok().and_then(|all| all.get(key).cloned());
        agent
            .and_then(|agent| agent.lock().ok()?.live.as_ref().map(|live| live.locale))
            .unwrap_or_else(crate::session_locale::SessionLocale::capture)
    }

    /// Whether `key`'s agent is answering someone now.
    pub(crate) fn busy(&self, key: &str) -> bool {
        let agent = self.all.lock().ok().and_then(|all| all.get(key).cloned());
        agent.is_some_and(|agent| agent.try_lock().is_err())
    }

    /// Whether `key`'s agent has its process.
    #[cfg(test)]
    pub(crate) fn awake(&self, key: &str) -> bool {
        let agent = self.all.lock().ok().and_then(|all| all.get(key).cloned());
        agent.is_some_and(|agent| agent.lock().is_ok_and(|held| held.live.is_some()))
    }
}

impl Agent {
    fn answer(&mut self, wake: &Wake, question: &str, within: Duration) -> Result<Answer, String> {
        // A wake asking in another language than the process was born in
        // (the agent idled out between `locale_for` and here) starts anew.
        let held = self
            .live
            .take()
            .filter(|live| !live.gone())
            .and_then(|live| {
                if live.locale == wake.locale {
                    return Some(live);
                }
                live.resident.close();
                None
            });
        let (live, prompt, woke, proposed) = match held {
            Some(live) => (live, question.to_owned(), false, 0),
            None => {
                let day = today();
                crate::project_memory::seed(wake.root, &day)?;
                let live = start(wake, self.session.as_deref())?;
                match self.recheck(&live, wake, &day, within) {
                    Ok(Some(proposed)) => (live, question.to_owned(), true, proposed),
                    Ok(None) => (live, woken(wake, question), true, 0),
                    Err(why) => {
                        live.resident.close();
                        return Err(why);
                    }
                }
            }
        };
        match live.turn(&prompt, within) {
            Ok((text, session)) => {
                self.session = session.or(self.session.take());
                self.live = Some(live);
                Ok(Answer {
                    text,
                    woke,
                    proposed,
                })
            }
            Err(why) => {
                live.resident.close();
                Err(why)
            }
        }
    }

    /// On a wake, and only then: the entries resting on files the default
    /// branch changed are re-checked in the wake's first turn, and each stale
    /// one is proposed, never edited. `None` when nothing was flagged, so the
    /// question goes in that first turn.
    fn recheck(
        &mut self,
        live: &Live,
        wake: &Wake,
        day: &str,
        within: Duration,
    ) -> Result<Option<usize>, String> {
        let Some(flagged) = crate::project_memory::flagged(wake.root) else {
            return Ok(None);
        };
        let mut proposed = None;
        if !flagged.entries.is_empty() {
            let asked = crate::project_lessons::rechecking(&flagged.entries);
            let (said, session) = live.turn(&woken(wake, &asked), within)?;
            self.session = session.or(self.session.take());
            let stale = crate::project_lessons::stale_in(&said, &flagged.entries);
            for (source, text) in &stale {
                crate::project_memory::propose(wake.root, day, source, std::slice::from_ref(text))?;
            }
            proposed = Some(stale.len());
        }
        crate::project_memory::checked(wake.root, &flagged.tip)?;
        Ok(proposed)
    }
}

impl Live {
    /// Whether its process ended while nobody asked.
    fn gone(&self) -> bool {
        self.heard
            .try_iter()
            .any(|heard| matches!(heard, Heard::Gone))
    }

    /// The answer, and the session that gave it, within `within`. Work the
    /// turn left in the background ends in a turn of its own, which is still
    /// this answer: read on, or that turn would answer whoever asks next.
    fn turn(&self, prompt: &str, within: Duration) -> Result<(String, Option<String>), String> {
        if !self.resident.say(prompt) {
            return Err("the project agent stopped listening: ask again".to_owned());
        }
        let until = Instant::now() + within;
        let mut said = Said::default();
        let mut running = Running::default();
        loop {
            match self
                .heard
                .recv_timeout(until.saturating_duration_since(Instant::now()))
            {
                Ok(Heard::Part(part)) => {
                    running.saw(&part);
                    said.heard(part);
                }
                Ok(Heard::Ended(ended)) if ended.end.is_error => {
                    return Err(format!("the project agent failed: {}", said.text()))
                }
                Ok(Heard::Ended(ended)) if running.idle() => {
                    return Ok((said.text(), ended.session_id))
                }
                Ok(Heard::Ended(_) | Heard::Control(_)) => {}
                Ok(Heard::Gone) | Err(RecvTimeoutError::Disconnected) => {
                    return Err("the project agent's process ended before it answered".to_owned())
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "the project agent did not answer within {} minutes: ask again",
                        within.as_secs().div_ceil(60)
                    ))
                }
            }
        }
    }
}

fn start(wake: &Wake, session: Option<&str>) -> Result<Live, String> {
    let driver = devpit_agentcli::driver::driver("claude").ok_or(NOT_STARTED)?;
    let (tell, heard) = mpsc::channel();
    // What the repository fences off still binds it; what it allows does not.
    let repo = crate::project_agent_repo::denied(wake.root);
    let denied: Vec<&str> = DENIED
        .iter()
        .copied()
        .chain(repo.iter().map(String::as_str))
        .collect();
    let turn = Say {
        command: wake.command,
        env: wake.env,
        prompt: "",
        cwd: wake.root,
        model: None,
        budget_usd: None,
        session_id: session,
        fork_at: None,
        permission: Some(READ_ONLY),
        disallowed: &denied,
        allowed: &[],
        settings: None,
        // The person's own settings: a repository's allow rules would widen
        // what plan mode lets an agent nobody asked to start run.
        setting_sources: Some("user"),
        mcp_config: wake.mcp_config,
        effort: None,
        control: None,
        on_session: None,
        add_dirs: &[],
        name: None,
    };
    let resident = Resident::start(driver, &turn, Arc::new(|_: &str| {}), move |heard| {
        let _ = tell.send(heard);
    })
    .map_err(|err| format!("{NOT_STARTED}: {err}"))?;
    Ok(Live {
        resident,
        heard,
        locale: wake.locale,
    })
}

/// The first message of a process: who it is, the project's own instructions,
/// which it no longer loads itself, its memory, then the question.
fn woken(wake: &Wake, question: &str) -> String {
    let rules = crate::project_agent_repo::instructions(wake.root);
    let memory = crate::project_memory::summary(wake.root).unwrap_or_default();
    t_for(
        wake.locale.locale(),
        "projectAgent.woken",
        &[
            ("name", wake.name),
            ("root", &wake.root.display().to_string()),
            ("rules", &rules),
            ("memory", &memory),
            ("question", question),
        ],
    )
}

/// What a card's brief is asked with.
pub(crate) fn brief_prompt(
    locale: crate::session_locale::SessionLocale,
    number: Option<u32>,
    title: &str,
    body: &str,
    lessons: &[crate::project_memory::Entry],
) -> String {
    let card = number.map(|n| format!("#{n} ")).unwrap_or_default();
    let lessons: String = lessons
        .iter()
        .map(|one| format!("\n- {} · {} · {}", one.day, one.source, one.text))
        .collect();
    let lessons = if lessons.is_empty() {
        String::new()
    } else {
        t_for(
            locale.locale(),
            "projectAgent.briefLessons",
            &[("lessons", &lessons)],
        )
    };
    t_for(
        locale.locale(),
        "projectAgent.brief",
        &[
            ("card", &card),
            ("title", title),
            ("body", body),
            ("lessons", &lessons),
        ],
    )
}

/// Keeps what a session wants remembered as a proposal from `source`, for
/// the person to approve, with `summary` as its plain line; answers the
/// memory file it would go to.
pub(crate) fn propose_for_session(
    root: &Path,
    day: &str,
    source: &str,
    kind: &str,
    text: &str,
    summary: Option<&str>,
) -> Result<&'static str, String> {
    let (file, said) = proposal_line(root, kind, text, summary)?;
    crate::project_memory::propose(root, day, source, &[said])?;
    Ok(file)
}

/// A proposal of `kind` saying `text`, as `proposed.md` keeps it, and the
/// memory file it goes to; refused past one line or too many waiting.
fn proposal_line(
    root: &Path,
    kind: &str,
    text: &str,
    summary: Option<&str>,
) -> Result<(&'static str, String), String> {
    let file = match kind {
        "fact" => "facts.md",
        "lesson" => "lessons.md",
        "decision" => "decisions.md",
        other => return Err(format!("`kind` is fact, lesson or decision, not `{other}`")),
    };
    // One line of the memory, whatever the session sent.
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("what to propose? pass `text`".to_owned());
    }
    if text.chars().count() > PROPOSAL_CHARS {
        return Err(format!(
            "a proposal is one line of at most {PROPOSAL_CHARS} characters"
        ));
    }
    if summary.is_some_and(|summary| summary.chars().count() > SUMMARY_CHARS) {
        return Err(format!(
            "`summary` is one plain line of at most {SUMMARY_CHARS} characters"
        ));
    }
    if crate::project_memory::proposals(root).len() >= PENDING {
        return Err(format!(
            "{PENDING} proposals already wait for the person: ask them to decide those first"
        ));
    }
    let said = crate::project_memory::aimed(file, &text, None);
    Ok((file, crate::project_memory::summed(said, summary)))
}

/// `prompt`, telling a session to consult its project's agent first; as it
/// was for a project whose agent was never asked.
pub(crate) fn nudged(
    locale: crate::session_locale::SessionLocale,
    prompt: &str,
    root: &Path,
) -> String {
    let heading = nudge_heading(locale.locale());
    // Already nudged, in whichever language it was.
    let nudged_before = [Locale::En, Locale::PtBr]
        .into_iter()
        .any(|one| prompt.contains(&nudge_heading(one)));
    if prompt.trim().is_empty() || nudged_before || !root.join(crate::project_memory::DIR).is_dir()
    {
        return prompt.to_owned();
    }
    let body = t_for(
        locale.locale(),
        "projectAgent.nudge",
        &[("questions", &QUESTIONS.to_string())],
    );
    format!("{}\n\n{heading}\n\n{body}", prompt.trim_end())
}

/// The session a consult comes from, within its project: the pane it runs
/// in, else where it stands. What signs a comment names the CLI, not this.
pub(crate) fn session_of(project_id: &str, params: &Value, cwd: &Path) -> String {
    let pane = params
        .get("pane")
        .and_then(Value::as_str)
        .filter(|pane| !pane.is_empty());
    match pane {
        Some(pane) => format!("{project_id} pane {pane}"),
        None => format!("{project_id} at {}", cwd.display()),
    }
}

/// The profile of an orchestrator linked to `project_id`, which its agent is
/// woken under when no orchestrator is asking.
pub(crate) fn linked_profile(projects: &[Project], project_id: &str) -> Result<String, String> {
    projects
        .iter()
        .filter(|one| {
            crate::orchestrator_links::linked(Path::new(&one.root_path))
                .iter()
                .any(|id| id == project_id)
        })
        .find_map(|one| one.orchestrator.clone())
        .ok_or_else(|| "no orchestrator is linked to this project".to_owned())
}

/// `project_agent_consult` and `project_agent_propose`, for a session of
/// `here`: its own project's agent, never another's, and never an orchestrator.
pub(crate) fn from_session(
    app: Option<&AppHandle>,
    here: &Project,
    projects: &[Project],
    asked: &crate::agent_api::Asked,
) -> Result<Value, String> {
    if here.orchestrator.is_some() {
        return Err(
            "an orchestrator asks a project's agent with devpit_project_agent_ask".to_owned(),
        );
    }
    let root = Path::new(&here.root_path);
    if !root.join(crate::project_memory::DIR).is_dir() {
        return Err(
            "this project has no project agent yet: it gets one once its agent has learned the project"
                .to_owned(),
        );
    }
    let text = |name: &str| {
        asked
            .params
            .get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let cwd = Path::new(&asked.cwd);
    if asked.method == "project_agent_propose" {
        let board = crate::board::board_still_now(here.id.clone()).map_err(|err| err.message)?;
        let card = match text("cardId") {
            Some(id) => board.cards.iter().find(|card| card.id == id),
            None => crate::agent_api::card_at(&board, cwd),
        }
        .ok_or("which card did it come from? pass `cardId`")?;
        let source = card
            .number
            .map_or_else(|| card.id.clone(), |number| format!("#{number}"));
        let file = propose_for_session(
            root,
            &today(),
            &source,
            text("kind").unwrap_or_default(),
            text("text").unwrap_or_default(),
            text("summary"),
        )?;
        if let Some(app) = app {
            let _ = app.emit("lessons:proposed", &here.id);
        }
        return Ok(json!({
            "project": here.name,
            "proposed": file,
            "source": source,
            "waiting": "for the person's Approve, Edit or Discard",
        }));
    }
    let question = text("question").ok_or("what to ask? pass `question`")?;
    let app = app.ok_or("devpit's window is not running")?;
    let locale = app.state::<Agents>().locale_for(&here.id);
    let (command, env, mcp) = waking(&linked_profile(projects, &here.id)?, locale)?;
    let wake = Wake {
        command: &command,
        env: &env,
        root,
        name: &here.name,
        mcp_config: mcp.as_deref(),
        locale,
    };
    let session = session_of(&here.id, &asked.params, cwd);
    let (answer, left) = app
        .state::<Agents>()
        .consult(&here.id, &session, &wake, question)?;
    if answer.proposed > 0 {
        let _ = app.emit("lessons:proposed", &here.id);
    }
    Ok(json!({ "project": here.name, "answer": answer.text, "woke": answer.woke, "left": left }))
}

pub(crate) fn today() -> String {
    devpit_agentcli::spend_scan::day_of(devpit_core::reports::now() as i64)
}

/// The answer: the agent's own text after its last tool or thought.
#[derive(Default)]
struct Said {
    run: String,
    broken: bool,
}

impl Said {
    fn heard(&mut self, part: Part) {
        match part {
            Part::Text { text, parent: None } => {
                if std::mem::take(&mut self.broken) {
                    self.run.clear();
                }
                self.run.push_str(&text);
            }
            // A subagent's words are not the answer.
            Part::Text { .. } => {}
            _ => self.broken = true,
        }
    }

    fn text(&self) -> String {
        self.run.trim().to_owned()
    }
}

/// An agent's command, its environment and devpit's MCP file.
pub(crate) type Waking = (String, Vec<(String, String)>, Option<String>);

/// What an agent under `profile` is started with.
pub(crate) fn waking(
    profile: &str,
    locale: crate::session_locale::SessionLocale,
) -> Result<Waking, String> {
    let (found, command) = crate::chat_turn::spawnable(profile).map_err(|err| err.message)?;
    if found.driver != "claude" {
        return Err(format!(
            "a project agent runs on Claude Code, and this orchestrator's profile runs {}",
            found.driver
        ));
    }
    let mut env = devpit_agentcli::running::runner(&found).env;
    env.push(locale.var());
    Ok((command, env, crate::agent_reach::chat_mcp(locale, &found)))
}

/// `project_agent_ask` and `project_agent_brief`, for the orchestrator whose
/// profile is `profile`, about `project`.
pub(crate) fn respond(
    app: Option<&AppHandle>,
    method: &str,
    profile: &str,
    project: &Project,
    params: &Value,
) -> Result<Value, String> {
    let app = app.ok_or("devpit's window is not running")?;
    let locale = app.state::<Agents>().locale_for(&project.id);
    let text = |name: &str| {
        params
            .get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let card_id = text("cardId");
    let question = if method == "project_agent_ask" {
        text("question").ok_or("what to ask? pass `question`")?
    } else {
        let card_id = card_id
            .as_deref()
            .ok_or("which card? pass `cardId` — devpit_board lists the cards")?;
        let store = crate::projects::store().map_err(|err| err.message)?;
        let owner = store
            .live_card_project(card_id)
            .map_err(|err| err.to_string())?;
        if owner.as_deref() != Some(project.id.as_str()) {
            return Err(format!("no card `{card_id}` on this project's board"));
        }
        let card = crate::cards::detail_of(project.id.clone(), card_id.to_owned())
            .map_err(|err| err.message)?
            .card;
        let lessons = crate::project_memory::lessons(Path::new(&project.root_path));
        brief_prompt(locale, card.number, &card.title, &card.body, &lessons)
    };
    let (command, env, mcp) = waking(profile, locale)?;
    let wake = Wake {
        command: &command,
        env: &env,
        root: Path::new(&project.root_path),
        name: &project.name,
        mcp_config: mcp.as_deref(),
        locale,
    };
    let answer = app.state::<Agents>().ask(&project.id, &wake, &question)?;
    if answer.proposed > 0 {
        let _ = app.emit("lessons:proposed", &project.id);
    }
    Ok(match card_id {
        Some(card_id) if method == "project_agent_brief" => {
            json!({ "project": project.name, "cardId": card_id, "brief": answer.text, "woke": answer.woke })
        }
        _ => json!({ "project": project.name, "answer": answer.text, "woke": answer.woke }),
    })
}

/// The person's question from the "Ask the project" chat, asked so that its
/// answer names the files it rests on.
pub(crate) fn chat_prompt(locale: crate::session_locale::SessionLocale, question: &str) -> String {
    t_for(
        locale.locale(),
        "projectAgent.chat",
        &[("question", question)],
    )
}

/// The files of `root` that `answer` names, each once and in the order named:
/// a path from the root, or an absolute one inside it, with any `:line` cut.
pub(crate) fn cited(root: &Path, answer: &str) -> Vec<String> {
    let Ok(base) = root.canonicalize() else {
        return Vec::new();
    };
    let mut found: Vec<String> = Vec::new();
    for word in answer.split(|c: char| c.is_whitespace() || "`'\"()[]<>{},;*|#".contains(c)) {
        if found.len() == CITED {
            break;
        }
        let word = word.split(':').next().unwrap_or_default();
        let word = word.trim_end_matches('.').trim_start_matches("./");
        if word.is_empty() || !word.contains(['/', '.']) {
            continue;
        }
        let named = Path::new(word);
        let path = match named
            .strip_prefix(root)
            .or_else(|_| named.strip_prefix(&base))
        {
            Ok(inside) => inside,
            Err(_) if named.is_absolute() => continue,
            Err(_) => named,
        };
        if let Some(path) = path.to_str().filter(|path| keeps(&base, path, &found)) {
            found.push(path.to_owned());
        }
    }
    found
}

/// Whether `path` is a file inside `base`, through its symlinks, not yet found.
fn keeps(base: &Path, path: &str, found: &[String]) -> bool {
    !path.is_empty()
        && !found.iter().any(|one| one == path)
        && base
            .join(path)
            .canonicalize()
            .is_ok_and(|real| real.starts_with(base) && real.is_file())
}

/// The chat's question to `key`'s agent, the same resident process the
/// orchestrator asks; and how many stale entries its wake proposed.
pub(crate) fn chat(
    agents: &Agents,
    key: &str,
    wake: &Wake,
    question: &str,
) -> Result<(ProjectAgentAnswer, usize), String> {
    let answer = agents.ask(key, wake, &chat_prompt(wake.locale, question))?;
    let cited = cited(wake.root, &answer.text);
    Ok((
        ProjectAgentAnswer {
            answer: answer.text,
            woke: answer.woke,
            cited,
        },
        answer.proposed,
    ))
}

/// An answer kept as a fact resting on the files it cited: a proposal, which
/// changes the memory only once the person approves it, or at once when
/// Labs accepts such facts (`accept`).
pub(crate) fn chat_fact(
    root: &Path,
    day: &str,
    text: &str,
    cited: &[String],
    accept: bool,
) -> Result<(), String> {
    let files = self::cited(root, &cited.join(" "));
    if files.is_empty() {
        return Err(
            "a fact rests on the files its answer names, and this one names none".to_owned(),
        );
    }
    let (_, said) = proposal_line(root, "fact", text, None)?;
    crate::project_memory::propose_or_accept(root, day, &files.join(", "), &[said], accept)
        .map(|_| ())
}

/// The project asked from its sidebar: never an orchestrator's.
pub(crate) fn sidebar_project(projects: &[Project], project_id: &str) -> Result<Project, RpcError> {
    projects
        .iter()
        .find(|one| one.id == project_id && one.orchestrator.is_none())
        .cloned()
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "that project is gone"))
}

/// The chat's commands are refused while Labs has the project agent off, or
/// the person has not turned it on for the project, as its MCP tools are.
pub(crate) fn labs_on(store: &devpit_core::Store, project: &Project) -> Result<(), RpcError> {
    if crate::project_onboarding::on_for(store, project) {
        Ok(())
    } else {
        Err(RpcError::new(
            ErrorCode::Conflict,
            crate::agent_api::LABS_OFF,
        ))
    }
}

/// `project_agent.chat` — the person asks a project's agent from its sidebar.
#[tauri::command]
#[specta::specta]
pub async fn project_agent_chat(
    app: AppHandle,
    project_id: String,
    question: String,
) -> Result<ProjectAgentAnswer, RpcError> {
    crate::off_main::blocking(move || {
        let refused = |why: String| RpcError::new(ErrorCode::Conflict, why);
        let question = question.trim();
        if question.is_empty() {
            return Err(RpcError::new(ErrorCode::Invalid, "what to ask?"));
        }
        let listed = crate::projects::project_list_now()?;
        let project = sidebar_project(&listed.projects, &project_id)?;
        labs_on(&crate::projects::store()?, &project)?;
        let profile = linked_profile(&listed.projects, &project.id).map_err(refused)?;
        let locale = app.state::<Agents>().locale_for(&project.id);
        let (command, env, mcp) = waking(&profile, locale).map_err(refused)?;
        let wake = Wake {
            command: &command,
            env: &env,
            root: Path::new(&project.root_path),
            name: &project.name,
            mcp_config: mcp.as_deref(),
            locale,
        };
        let (answer, proposed) =
            chat(&app.state::<Agents>(), &project.id, &wake, question).map_err(refused)?;
        if proposed > 0 {
            let _ = app.emit("lessons:proposed", &project.id);
        }
        Ok(answer)
    })
    .await
}

/// `project_agent.fact` — an answer proposed as a fact, waiting for the person.
#[tauri::command]
#[specta::specta]
pub async fn project_agent_fact(
    app: AppHandle,
    project_id: String,
    text: String,
    cited: Vec<String>,
) -> Result<LessonProposals, RpcError> {
    crate::off_main::blocking(move || {
        let store = crate::projects::store()?;
        let listed = crate::projects::project_list_now()?;
        let project = sidebar_project(&listed.projects, &project_id)?;
        labs_on(&store, &project)?;
        let accept = crate::project_onboarding::accepts_file_facts(&store, &project.id);
        chat_fact(
            Path::new(&project.root_path),
            &today(),
            &text,
            &cited,
            accept,
        )
        .map_err(|why| RpcError::new(ErrorCode::Invalid, why))?;
        let _ = app.emit("lessons:proposed", &project.id);
        crate::project_lessons::waiting()
    })
    .await
}

#[cfg(all(test, unix))]
#[path = "project_agent_tests.rs"]
mod tests;
