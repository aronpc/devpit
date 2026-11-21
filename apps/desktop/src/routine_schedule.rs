//! A routine's rules in one place: what saves, when its next run is, the
//! zone a routine's days are in, and the free prompt an old notice becomes —
//! the same rules for a free prompt and for the four warnings carried over
//! from the closed format.

use devpit_rpc::{
    Cadence, ErrorCode, Kept, Routine, RoutineKind, RpcError, Warning, LEAST_INTERVAL_MINUTES,
};

/// The most characters one routine's prompt holds: past them it cannot be
/// read where it runs.
pub(crate) const MOST_PROMPT_CHARS: usize = 16_000;

/// The most routines one orchestrator keeps.
pub(crate) const MOST_ROUTINES: usize = 20;

/// Why `routine` cannot be kept, if it cannot.
pub(crate) fn invalid(routine: &Routine) -> Option<String> {
    match routine {
        Routine::Prompt { prompt, cadence } => {
            if prompt.trim().is_empty() {
                return Some("a routine needs a prompt".to_owned());
            }
            if prompt.chars().count() > MOST_PROMPT_CHARS {
                return Some(format!(
                    "a routine's prompt stops at {MOST_PROMPT_CHARS} characters"
                ));
            }
            match cadence {
                Cadence::Fixed {
                    minute,
                    days,
                    offset_minutes,
                    ..
                } => fixed_invalid(*minute, days, *offset_minutes),
                Cadence::Interval { every_minutes } => (*every_minutes < LEAST_INTERVAL_MINUTES)
                    .then(|| {
                        format!("a routine runs at least every {LEAST_INTERVAL_MINUTES} minutes")
                    }),
            }
        }
        Routine::Warning {
            minute,
            days,
            offset_minutes,
            ..
        } => fixed_invalid(*minute, days, *offset_minutes),
    }
}

/// Why a time of day with days in a zone cannot be kept.
fn fixed_invalid(minute: u32, days: &[u32], offset_minutes: i32) -> Option<String> {
    if minute >= 24 * 60 {
        return Some("a routine runs at a time of the day".to_owned());
    }
    if days.iter().any(|day| *day > 6) {
        return Some("days go from 0, Sunday, to 6, Saturday".to_owned());
    }
    if offset_minutes.abs() > 14 * 60 {
        return Some("that is not a time zone".to_owned());
    }
    None
}

/// The first moment after `after` that `routine` runs: its minute on one of
/// its days, at its offset, or one interval past `after`.
pub(crate) fn next_run(routine: &Routine, after: i64) -> i64 {
    match routine {
        Routine::Warning {
            minute,
            days,
            offset_minutes,
            ..
        }
        | Routine::Prompt {
            cadence:
                Cadence::Fixed {
                    minute,
                    days,
                    offset_minutes,
                    ..
                },
            ..
        } => {
            let offset = i64::from(*offset_minutes) * 60;
            let day = (after + offset).div_euclid(86_400);
            (0..=7)
                .map(|ahead| (day + ahead) * 86_400 + i64::from(*minute) * 60 - offset)
                .find(|&at| {
                    let (weekday, _) = crate::channel_rules::local(at, *offset_minutes);
                    at > after && (days.is_empty() || days.contains(&weekday))
                })
                .unwrap_or(after + 86_400)
        }
        Routine::Prompt {
            cadence: Cadence::Interval { every_minutes },
            ..
        } => after + i64::from(*every_minutes) * 60,
    }
}

/// A routine kept, new or changed: its next run counted from `now`. A new
/// routine past [`MOST_ROUTINES`] is refused — the person's list is their
/// whole attention.
pub(crate) fn saved(
    all: &mut Vec<Kept>,
    id: Option<&str>,
    routine: Routine,
    now: i64,
) -> Result<String, RpcError> {
    if let Some(why) = invalid(&routine) {
        return Err(RpcError::new(ErrorCode::Invalid, why));
    }
    let next_at = Some(next_run(&routine, now));
    if let Some(id) = id {
        let kept = all
            .iter_mut()
            .find(|one| one.id == id)
            .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such routine"))?;
        kept.routine = routine;
        kept.next_at = next_at;
        return Ok(id.to_owned());
    }
    if all.len() >= MOST_ROUTINES {
        return Err(RpcError::new(
            ErrorCode::Invalid,
            format!("{MOST_ROUTINES} routines are all one orchestrator keeps: retire one first"),
        ));
    }
    let id = format!("routine_{}", ulid::Ulid::generate());
    all.push(Kept {
        id: id.clone(),
        routine,
        paused: false,
        last_run: None,
        next_at,
    });
    Ok(id)
}

/// Paused, a routine does not run. Resumed, what came due while it was
/// away is one execution: the next time it had stays, and the cadence
/// moves on only once that one is delivered.
pub(crate) fn paused(all: &mut [Kept], id: &str, paused: bool, now: i64) -> Result<(), RpcError> {
    let kept = all
        .iter_mut()
        .find(|one| one.id == id)
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such routine"))?;
    kept.paused = paused;
    // Kept state older than next times has none to keep: the resume is
    // where it gets one.
    if !paused && kept.next_at.is_none() {
        kept.next_at = Some(next_run(&kept.routine, now));
    }
    Ok(())
}

/// The window said `zone` sits at `offset` from UTC now: a routine timed in
/// that zone moves with it, its next run counted again from `now`. An
/// interval has no zone to move. Answers whether the routine moved.
pub(crate) fn retimed(kept: &mut Kept, zone: &str, offset: i32, now: i64) -> bool {
    let moved = match &mut kept.routine {
        Routine::Warning {
            zone: in_zone,
            offset_minutes,
            ..
        }
        | Routine::Prompt {
            cadence:
                Cadence::Fixed {
                    zone: in_zone,
                    offset_minutes,
                    ..
                },
            ..
        } => {
            if in_zone.as_str() == zone && *offset_minutes != offset {
                *offset_minutes = offset;
                true
            } else {
                false
            }
        }
        Routine::Prompt {
            cadence: Cadence::Interval { .. },
            ..
        } => false,
    };
    if moved {
        kept.next_at = Some(next_run(&kept.routine, now));
    }
    moved
}

/// One of the four warnings as the open format keeps it.
pub(crate) fn as_routine(warning: &Warning) -> Routine {
    Routine::Warning {
        warning: warning.kind,
        minute: warning.minute,
        days: warning.days.clone(),
        zone: warning.zone.clone(),
        offset_minutes: warning.offset_minutes,
    }
}

/// The warning a routine still is, for a screen that reads it as one; a
/// free prompt is none of them.
pub(crate) fn carried(routine: &Routine) -> Option<Warning> {
    match routine {
        Routine::Warning {
            warning,
            minute,
            days,
            zone,
            offset_minutes,
        } => Some(Warning {
            kind: *warning,
            minute: *minute,
            days: days.clone(),
            zone: zone.clone(),
            offset_minutes: *offset_minutes,
        }),
        Routine::Prompt { .. } => None,
    }
}

/// What an old notice routine opens as: a free prompt on the same cadence,
/// asking what the notice told. Saved over its own id, nothing else about
/// the routine moves.
// The pane that opens an old notice for editing calls this; until it does,
// only the test does.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn equivalent(routine: &Routine) -> Routine {
    match routine {
        Routine::Prompt { .. } => routine.clone(),
        Routine::Warning {
            warning,
            minute,
            days,
            zone,
            offset_minutes,
        } => Routine::Prompt {
            prompt: said(*warning),
            cadence: Cadence::Fixed {
                minute: *minute,
                days: days.clone(),
                zone: zone.clone(),
                offset_minutes: *offset_minutes,
            },
        },
    }
}

/// What each warning asks for, in the words a free prompt says them.
fn said(kind: RoutineKind) -> String {
    match kind {
        RoutineKind::Morning => {
            "Give me the comeback briefing: sessions since the last run, merged pull requests, and decisions waiting on me.".to_owned()
        }
        RoutineKind::Ci => {
            "Look at the open pull requests of the linked projects and tell me which have failing checks.".to_owned()
        }
        RoutineKind::Prs => {
            "List the open pull requests of the linked projects waiting on me, with what each waits on.".to_owned()
        }
        RoutineKind::Review => {
            "List the cards waiting in review in the linked projects, with what holds each.".to_owned()
        }
    }
}

#[cfg(test)]
#[path = "routine_schedule_tests.rs"]
mod tests;
