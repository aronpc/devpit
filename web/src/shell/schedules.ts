import type { Cadence, RoutineRuns, RoutineKind, Schedule, ScheduleState, Warning } from '../gen/bindings'
import { t } from '../i18n'
import { formatDate } from '../i18n/format'
import { minutes, offsetNow } from './channelRules'

/* What the Schedules pane says about a row, apart from how it draws it. */

export const ROUTINES: ReadonlyArray<readonly [RoutineKind, string]> = [
  ['morning', 'Morning summary'],
  ['ci', 'CI failures'],
  ['prs', 'Pull requests waiting'],
  ['review', 'Cards waiting in review'],
]

export const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']

/** The most runs one orchestrator's routines make in a day, as the count
 * beside each row reads it: the contract's `MOST_RUNS_A_DAY`. */
export const MOST_RUNS_A_DAY = 288

/** The shortest interval a routine runs at, which is what makes a day's
 * ceiling a day's worth. */
export const LEAST_INTERVAL_MINUTES = 5

/** The most characters one routine's prompt holds: the backend stops at
 * them, and so does the box the prompt is written in. */
export const MOST_PROMPT_CHARS = 16_000

const STATES: Record<ScheduleState, string> = { waiting: 'Waiting', due: 'Went off', done: 'Done', paused: 'Paused' }

export const stateSaid = (state: ScheduleState): string => STATES[state]

/** A cadence as the form holds it, before it is a routine's. */
export type HeldCadence =
  | { mode: 'fixed'; time: string; days: number[] }
  | { mode: 'interval'; every: string; unit: 'minutes' | 'hours' }

/** Why the cadence as the form holds it cannot be saved, if it cannot. */
export function cadenceProblem(held: HeldCadence): string | null {
  if (held.mode === 'fixed') {
    return /^([01]\d|2[0-3]):[0-5]\d$/.test(held.time) ? null : t('workspace.schedules.problem.time')
  }
  const every = Number(held.every)
  if (!Number.isInteger(every) || every < 1) return t('workspace.schedules.problem.whole')
  const total = held.unit === 'hours' ? every * 60 : every
  return total >= LEAST_INTERVAL_MINUTES ? null : t('workspace.schedules.problem.least', { least: LEAST_INTERVAL_MINUTES })
}

/** The cadence the person set, once `cadenceProblem` has nothing to say. */
export function cadenceOf(held: HeldCadence): Cadence {
  if (held.mode === 'fixed') {
    return { kind: 'fixed', minute: minutes(held.time), days: held.days, zone: zoneNow(), offsetMinutes: offsetNow() }
  }
  const every = Number(held.every)
  return { kind: 'interval', everyMinutes: held.unit === 'hours' ? every * 60 : every }
}

/** What a routine's runs say on its row: the day's count against its
 * ceiling, a run that waits to be delivered, the failures since the last
 * clean one, and a day the ceiling stopped. */
export function runsSaid(runs: RoutineRuns | null): string {
  if (!runs) return '—'
  return [
    runs.capped ? t('workspace.schedules.runs.capped') : null,
    t('workspace.schedules.runs.today', { today: runs.today, most: MOST_RUNS_A_DAY }),
    runs.pending ? t('workspace.schedules.runs.pending') : null,
    runs.failures === 0 ? null : t('workspace.schedules.runs.failed', { count: runs.failures }),
  ]
    .filter(Boolean)
    .join(' · ')
}

/** Whether it repeats, and when: a reminder goes off once. */
export function repeatSaid(routine: Warning | null): string {
  if (!routine) return 'Once'
  const days = [...new Set(routine.days)].sort()
  if (days.length === 0 || days.length === 7) return 'Every day'
  if (days.join() === '1,2,3,4,5') return 'Weekdays'
  if (days.join() === '0,6') return 'Weekends'
  return days.map((day) => DAYS[day]).join(', ')
}

/** The day, the time and the zone: a routine's own zone, else this window's. */
export function whenSaid(at: number | null, zone?: string | null): string {
  if (at === null) return '—'
  const options: Intl.DateTimeFormatOptions = { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', timeZoneName: 'short' }
  try {
    return formatDate(new Date(at * 1000), zone ? { ...options, timeZone: zone } : options)
  } catch {
    return formatDate(new Date(at * 1000), options)
  }
}

/** The zone this window is in, as the routines keep it. */
export const zoneNow = (): string => Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'

/** Seconds since the epoch as a `datetime-local` value, in this window's zone, and back. */
export function localInput(at: number): string {
  const date = new Date(at * 1000)
  const pad = (n: number): string => String(n).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`
}

export const fromInput = (value: string): number | null => {
  const at = new Date(value).getTime()
  return Number.isFinite(at) ? Math.floor(at / 1000) : null
}

/** Where a row lives: its project, and a reminder's card. */
export const whereSaid = (row: Schedule): string => [row.project, row.cardNumber !== null ? `#${row.cardNumber}` : null].filter(Boolean).join(' · ')
