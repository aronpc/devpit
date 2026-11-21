import { afterEach, describe, expect, it } from 'vitest'

import type { RoutineRuns } from '../gen/bindings'
import { setLocale } from '../i18n'
import { cadenceOf, cadenceProblem, repeatSaid, runsSaid, stateSaid, whenSaid } from './schedules'

afterEach(() => setLocale('en'))

const routine = (days: number[]) => ({ kind: 'morning' as const, minute: 540, days, zone: 'UTC', offsetMinutes: 0 })

describe('what a Schedules row says', () => {
  it('says whether it repeats', () => {
    expect(repeatSaid(null)).toBe('Once')
    expect(repeatSaid(routine([]))).toBe('Every day')
    expect(repeatSaid(routine([5, 1, 2, 3, 4]))).toBe('Weekdays')
    expect(repeatSaid(routine([6, 0]))).toBe('Weekends')
    expect(repeatSaid(routine([1, 3]))).toBe('Mon, Wed')
  })

  it('says its state in words', () => {
    expect(stateSaid('due')).toBe('Went off')
    expect(stateSaid('paused')).toBe('Paused')
  })
})

describe('when a routine goes off', () => {
  /* Noon UTC is two different days on two different runners, so the month is
     what the test reads — the hour and the zone are the machine's. */
  const day = Date.UTC(2026, 0, 20, 12) / 1000

  it('says the date in the locale the person chose', () => {
    setLocale('en')
    expect(whenSaid(day)).toContain('Jan')
    setLocale('pt-BR')
    expect(whenSaid(day)).toContain('jan')
  })

  it('still says the date at a zone it does not know', () => {
    setLocale('en')
    expect(whenSaid(day, 'Mars/Olympus')).toContain('Jan')
  })

  it('says a dash when there is no date', () => {
    expect(whenSaid(null)).toBe('—')
  })
})

describe('the cadence a routine is saved on', () => {
  it('refuses a time that is not one, and an interval under five minutes', () => {
    expect(cadenceProblem({ mode: 'fixed', time: '', days: [1] })).toMatch(/time/)
    expect(cadenceProblem({ mode: 'fixed', time: '24:00', days: [1] })).toMatch(/time/)
    expect(cadenceProblem({ mode: 'interval', every: '4', unit: 'minutes' })).toMatch(/at least every 5 minutes/)
    expect(cadenceProblem({ mode: 'interval', every: '0', unit: 'hours' })).toBeTruthy()
    expect(cadenceProblem({ mode: 'interval', every: 'half', unit: 'minutes' })).toBeTruthy()
  })

  it('accepts a time of the day and an interval of five minutes or more', () => {
    expect(cadenceProblem({ mode: 'fixed', time: '09:30', days: [] })).toBeNull()
    expect(cadenceProblem({ mode: 'interval', every: '5', unit: 'minutes' })).toBeNull()
    expect(cadenceProblem({ mode: 'interval', every: '1', unit: 'hours' })).toBeNull()
  })

  it('builds the cadence the person set, minutes and hours alike', () => {
    expect(cadenceOf({ mode: 'fixed', time: '07:30', days: [1, 2] })).toEqual({ kind: 'fixed', minute: 450, days: [1, 2], zone: expect.any(String), offsetMinutes: expect.any(Number) })
    expect(cadenceOf({ mode: 'interval', every: '30', unit: 'minutes' })).toEqual({ kind: 'interval', everyMinutes: 30 })
    expect(cadenceOf({ mode: 'interval', every: '2', unit: 'hours' })).toEqual({ kind: 'interval', everyMinutes: 120 })
  })
})

describe('what a routine’s runs say on its row', () => {
  const runs = (over: Partial<RoutineRuns>): RoutineRuns => ({ pending: false, failures: 0, today: 0, capped: false, conversations: [], ...over })

  it('counts the day against its ceiling, with what waits and what failed', () => {
    expect(runsSaid(null)).toBe('—')
    expect(runsSaid(runs({}))).toBe('0/288 today')
    expect(runsSaid(runs({ pending: true, failures: 2, today: 12 }))).toBe('12/288 today · Pending, retrying · 2 failed runs')
    expect(runsSaid(runs({ failures: 1 }))).toBe('0/288 today · 1 failed run')
  })

  it('says when the day’s ceiling stopped the routines', () => {
    expect(runsSaid(runs({ today: 288, capped: true }))).toBe('Stopped by the daily ceiling · 288/288 today')
  })
})
