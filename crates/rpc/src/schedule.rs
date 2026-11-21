//! An orchestrator's Schedules: the reminders it reaches and the routines the
//! person set, in one list, and Assistant mode.

use serde::{Deserialize, Serialize};
use specta::Type;

/// What a row is: a card's date, or a routine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleKind {
    Reminder,
    Routine,
}

/// Where a row stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleState {
    /// Still to go off.
    Waiting,
    /// Went off, and waits on the person.
    Due,
    /// Dealt with.
    Done,
    /// A routine the person paused.
    Paused,
}

/// What a routine tells when it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RoutineKind {
    /// The comeback briefing: sessions, merged pull requests, decisions waiting.
    Morning,
    /// Open pull requests whose checks fail.
    Ci,
    /// Open pull requests.
    Prs,
    /// Cards waiting in a lane whose role is check.
    Review,
}

/// One of the four warnings as the closed format kept it: all a routine
/// could be before free prompts, and all a carried one still is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    pub kind: RoutineKind,
    /// Minutes since midnight, local time.
    pub minute: u32,
    /// Days it runs, 0 = Sunday. Empty is every day.
    pub days: Vec<u32>,
    /// The zone the time is in, as the window named it.
    pub zone: String,
    /// That zone's offset from UTC in minutes, as the window last saw it:
    /// the process has no time zone database, the window does.
    pub offset_minutes: i32,
}

/// When a routine runs: at one time on some days, or every so many minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Cadence {
    /// Minutes since midnight on `days` (0 = Sunday; empty is every day) in
    /// `zone`, which sits `offset_minutes` from UTC as the window last saw it.
    #[serde(rename_all = "camelCase")]
    Fixed {
        minute: u32,
        days: Vec<u32>,
        zone: String,
        offset_minutes: i32,
    },
    /// Every `every_minutes` minutes, never fewer than
    /// [`LEAST_INTERVAL_MINUTES`]: a day holds at most [`MOST_RUNS_A_DAY`].
    #[serde(rename_all = "camelCase")]
    Interval { every_minutes: u32 },
}

/// A routine as the person set it: the free prompt the orchestrator is to
/// run, or one of the four warnings carried over from the closed format —
/// kept as the warning it was, and rewritten on disk only when the person
/// saves the routine anew.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Routine {
    /// A free prompt, run on one cadence.
    #[serde(rename_all = "camelCase")]
    Prompt {
        /// What the orchestrator is told, in the person's own words.
        prompt: String,
        cadence: Cadence,
    },
    /// One of the four warnings, preserved: it still only tells.
    #[serde(rename_all = "camelCase")]
    Warning {
        warning: RoutineKind,
        minute: u32,
        days: Vec<u32>,
        zone: String,
        offset_minutes: i32,
    },
}

/// The open format as it is written now, for reading it back.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum Open {
    #[serde(rename_all = "camelCase")]
    Prompt { prompt: String, cadence: Cadence },
    #[serde(rename_all = "camelCase")]
    Warning {
        warning: RoutineKind,
        minute: u32,
        days: Vec<u32>,
        zone: String,
        offset_minutes: i32,
    },
}

impl From<Open> for Routine {
    fn from(open: Open) -> Self {
        match open {
            Open::Prompt { prompt, cadence } => Routine::Prompt { prompt, cadence },
            Open::Warning {
                warning,
                minute,
                days,
                zone,
                offset_minutes,
            } => Routine::Warning {
                warning,
                minute,
                days,
                zone,
                offset_minutes,
            },
        }
    }
}

impl<'de> Deserialize<'de> for Routine {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // One object however it was written. The closed format saved the
        // kind as the tag — the migration table: `morning`, `ci`, `prs` and
        // `review` become the warning they named, and everything beside the
        // routine stays where it was.
        let read = serde_json::Value::deserialize(deserializer)?;
        if matches!(
            read.get("kind").and_then(serde_json::Value::as_str),
            Some("prompt" | "warning")
        ) {
            return serde_json::from_value::<Open>(read)
                .map(Into::into)
                .map_err(serde::de::Error::custom);
        }
        serde_json::from_value::<Warning>(read)
            .map(|closed| Routine::Warning {
                warning: closed.kind,
                minute: closed.minute,
                days: closed.days,
                zone: closed.zone,
                offset_minutes: closed.offset_minutes,
            })
            .map_err(serde::de::Error::custom)
    }
}

/// The most runs one orchestrator's routines make in a day: at five minutes
/// apart, a day is full — past this the routines hold until the next day of
/// the window's zone, and the screen says so.
pub const MOST_RUNS_A_DAY: u32 = 288;

/// The shortest interval a routine runs at, which is what makes
/// [`MOST_RUNS_A_DAY`] a day's worth.
pub const LEAST_INTERVAL_MINUTES: u32 = 5;

/// A routine as an orchestrator's settings keep it. One saved before free
/// prompts still reads, as the warning it was; nothing is written back until
/// the person saves it anew.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub id: String,
    #[serde(flatten)]
    pub routine: Routine,
    #[serde(default)]
    pub paused: bool,
    /// Seconds since the epoch.
    #[serde(default)]
    pub last_run: Option<i64>,
    #[serde(default)]
    pub next_at: Option<i64>,
}

/// How a routine's runs stand: what the person needs to see of what
/// happened, what waits and what stopped it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RoutineRuns {
    /// A run whose time came and has not run yet.
    pub pending: bool,
    /// Runs that failed since the last one that did not.
    pub failures: u32,
    /// Runs so far today, counted in the window's zone's day — the
    /// orchestrator's one day, whatever zone a routine is timed in.
    pub today: u32,
    /// The day's ceiling ([`MOST_RUNS_A_DAY`]) was reached: no more runs
    /// until tomorrow.
    pub capped: bool,
    /// The conversations this routine started, by id.
    pub conversations: Vec<String>,
}

/// One row of Schedules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    /// The routine's id, or the reminder's card id.
    pub id: String,
    pub kind: ScheduleKind,
    pub title: String,
    /// When it goes off next, or went off; seconds since the epoch.
    pub at: Option<f64>,
    pub project_id: Option<String>,
    pub project: Option<String>,
    /// A reminder's card, `#42`.
    pub card_number: Option<u32>,
    /// A routine's settings; none for a reminder, which goes off once.
    pub routine: Option<Warning>,
    pub state: ScheduleState,
    /// When a routine last ran.
    pub last_run: Option<f64>,
    /// A routine's runs; none for a reminder.
    pub runs: Option<RoutineRuns>,
}

/// A reminder the orchestrator proposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProposedReminder {
    pub title: String,
    pub at: f64,
    pub project_id: String,
    pub project: Option<String>,
}

/// A schedule the orchestrator proposed: nothing is scheduled until the
/// person adds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleProposal {
    pub id: String,
    pub routine: Option<Warning>,
    pub reminder: Option<ProposedReminder>,
    /// Why, in the orchestrator's words.
    pub why: String,
}

/// A list, so tomorrow's field has somewhere to go.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Schedules {
    pub schedules: Vec<Schedule>,
    pub proposed: Vec<ScheduleProposal>,
}

/// Assistant mode for one orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AssistantMode {
    pub on: bool,
}

/// How an orchestrator's heartbeat looks while its Assistant mode is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Heartbeat {
    /// Minutes between two looks.
    pub minutes: u32,
    /// A session stopped on a question longer than this needs the person.
    pub waiting_minutes: u32,
    /// CI failing on an open pull request needs the person.
    pub ci: bool,
    /// A session stopped on a question needs the person.
    pub waiting: bool,
    /// A card in progress waiting on another needs the person.
    pub blocked: bool,
}

/// What happened while the person was away, in a few lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Briefing {
    /// Seconds since the epoch.
    pub since: f64,
    pub lines: Vec<String>,
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
mod tests;
