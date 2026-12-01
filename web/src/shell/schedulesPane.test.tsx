import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import type { Schedule, Schedules } from '../gen/bindings'
import { formatDate } from '../i18n/format'

/* Friday 2026-11-13, 12:00 UTC: 09:00 in São Paulo. */
const AT = 1_794_571_200

const routine: Schedule = {
  id: 'routine_1',
  kind: 'routine',
  title: 'Morning summary',
  at: AT,
  projectId: 'orch',
  project: 'Jhol',
  cardNumber: null,
  routine: { kind: 'morning', minute: 540, days: [1, 2, 3, 4, 5], zone: 'America/Sao_Paulo', offsetMinutes: -180 },
  state: 'waiting',
  lastRun: null,
  runs: { pending: false, failures: 0, today: 0, capped: false, conversations: [] },
}
/* A free prompt routine: no carried warning, and its runs to read. */
const prompt: Schedule = {
  id: 'routine_2',
  kind: 'routine',
  title: 'Summarize the open pull requests',
  at: AT,
  projectId: 'orch',
  project: 'Jhol',
  cardNumber: null,
  routine: null,
  state: 'waiting',
  lastRun: AT - 3600,
  runs: { pending: true, failures: 2, today: 12, capped: false, conversations: ['conv_7'] },
}
/* Paused, and its orchestrator's day full: the ceiling stopped it. */
const capped: Schedule = {
  id: 'routine_3',
  kind: 'routine',
  title: 'Watch the builds',
  at: AT + 4 * 3600,
  projectId: 'orch',
  project: 'Jhol',
  cardNumber: null,
  routine: null,
  state: 'paused',
  lastRun: AT - 7200,
  runs: { pending: false, failures: 0, today: 288, capped: true, conversations: [] },
}
const reminder: Schedule = {
  id: 'card_9',
  kind: 'reminder',
  title: 'Review the PR',
  at: AT + 3600,
  projectId: 'prj_api',
  project: 'api',
  cardNumber: 42,
  routine: null,
  state: 'due',
  lastRun: AT + 3600,
  runs: null,
}
const listed: Schedules = {
  schedules: [routine, prompt, capped, reminder],
  proposed: [{ id: 'proposal_1', routine: { ...routine.routine!, kind: 'ci', minute: 510 }, reminder: null, why: 'You asked for CI news each morning' }],
}

const called = vi.fn()
vi.mock('./live', () => ({
  ask: async (call: () => unknown) => ({ data: await call(), error: null, loading: false }),
  commands: new Proxy(
    {},
    {
      get: (_, name) =>
        typeof name !== 'string' || name === 'then'
          ? undefined
          : (...args: unknown[]) => {
          called(name, ...args)
          return name === 'orchestratorLinks' ? ['prj_api'] : listed
        },
    },
  ),
}))
vi.mock('./useShell', () => ({
  useShell: () => ({
    project: { id: 'orch', name: 'Jhol', orchestrator: 'claude' },
    projects: [
      { id: 'orch', name: 'Jhol', orchestrator: 'claude' },
      { id: 'prj_api', name: 'api', orchestrator: null },
      { id: 'prj_other', name: 'other', orchestrator: null },
    ],
  }),
}))
vi.mock('./window', () => ({ onCarried: () => () => {} }))

const { SchedulesPane } = await import('./SchedulesPane')

afterEach(() => {
  cleanup()
  called.mockClear()
})

const row = async (title: string): Promise<HTMLElement> => (await screen.findByText(title)).closest('[role="row"]') as HTMLElement
const calls = (name: string): unknown[][] => called.mock.calls.filter((one) => one[0] === name).map((one) => one.slice(1))
const saveable = (): HTMLButtonElement => screen.getByText('Save routine') as HTMLButtonElement

describe('the Schedules menu of an orchestrator', () => {
  it('lists each reminder and routine with its time, subject, place, repeat and state', async () => {
    render(<SchedulesPane />)
    const morning = await row('Morning summary')
    expect(within(morning).getByText(/09:00/)).toBeTruthy()
    expect(within(morning).getByText('Weekdays')).toBeTruthy()
    expect(within(morning).getByText('Waiting')).toBeTruthy()
    const pr = await row('Review the PR')
    expect(within(pr).getByText('api · #42')).toBeTruthy()
    expect(within(pr).getByText('Once')).toBeTruthy()
    expect(within(pr).getByText('Went off')).toBeTruthy()
  })

  it('pauses, edits and deletes a routine from its row', async () => {
    render(<SchedulesPane />)
    const morning = await row('Morning summary')
    fireEvent.click(within(morning).getByText('Pause'))
    expect(calls('scheduleRoutinePause')).toEqual([['orch', 'routine_1', true]])
    fireEvent.click(within(morning).getByText('Edit'))
    fireEvent.change(screen.getByLabelText('At'), { target: { value: '07:30' } })
    fireEvent.click(screen.getByText('Save routine'))
    expect(calls('scheduleRoutineSave')[0]).toEqual(['orch', 'routine_1', expect.objectContaining({ kind: 'warning', warning: 'morning', minute: 450, days: [1, 2, 3, 4, 5] })])
    fireEvent.click(within(morning).getByText('Delete'))
    expect(calls('scheduleRoutineDelete')).toEqual([['orch', 'routine_1']])
  })

  it('resolves, moves and deletes a reminder from its row', async () => {
    render(<SchedulesPane />)
    const pr = await row('Review the PR')
    fireEvent.click(within(pr).getByText('Resolve'))
    expect(calls('reminderDone')).toEqual([['card_9']])
    fireEvent.click(within(pr).getByText('Edit'))
    fireEvent.change(screen.getByLabelText('New time for Review the PR'), { target: { value: '2026-11-20T10:00' } })
    fireEvent.click(screen.getByText('Save'))
    const moved = calls('cardSetDue')[0]
    expect(moved.slice(0, 2)).toEqual(['prj_api', 'card_9'])
    expect(moved[2]).toBe(Math.floor(new Date('2026-11-20T10:00').getTime() / 1000))
    fireEvent.click(within(pr).getByText('Delete'))
    expect(calls('cardSetDue')[1]).toEqual(['prj_api', 'card_9', null, false])
  })

  it('makes a routine and a reminder by hand, on the orchestrator or a linked project', async () => {
    render(<SchedulesPane />)
    fireEvent.click(await screen.findByText('New routine'))
    fireEvent.change(screen.getByLabelText('Prompt'), { target: { value: 'Watch the board for stale cards' } })
    fireEvent.click(screen.getByText('Save routine'))
    expect(calls('scheduleRoutineSave')[0].slice(0, 2)).toEqual(['orch', null])
    expect(calls('scheduleRoutineSave')[0][2]).toEqual(expect.objectContaining({ kind: 'prompt', prompt: 'Watch the board for stale cards' }))

    fireEvent.click(screen.getByText('New reminder'))
    const on = screen.getByLabelText('On') as HTMLSelectElement
    expect([...on.options].map((one) => one.textContent)).toEqual(['Jhol', 'api'])
    fireEvent.change(screen.getByLabelText('Remind me of'), { target: { value: 'Pay the invoice' } })
    fireEvent.change(on, { target: { value: 'prj_api' } })
    fireEvent.click(screen.getByText('Save reminder'))
    expect(calls('scheduleRemind')[0].slice(0, 3)).toEqual(['orch', 'prj_api', 'Pay the invoice'])
  })

  it('adds what the orchestrator proposed only on the person’s click', async () => {
    render(<SchedulesPane />)
    const proposal = await screen.findByRole('group', { name: 'Proposed by the orchestrator' })
    expect(within(proposal).getByText('Proposed: CI failures at 08:30, weekdays')).toBeTruthy()
    expect(calls('scheduleProposal')).toEqual([])
    fireEvent.click(within(proposal).getByText('Add'))
    expect(calls('scheduleProposal')[0].slice(0, 3)).toEqual(['orch', 'proposal_1', true])
  })

  it('a_free_prompt_routine_is_saved_for_the_open_orchestrator_without_a_selector', async () => {
    render(<SchedulesPane />)
    fireEvent.click(await screen.findByText('New routine'))
    expect(screen.getByText('Routine for Jhol')).toBeTruthy()
    expect(screen.queryByRole('combobox', { name: 'Orchestrator' })).toBeNull()
    fireEvent.change(screen.getByLabelText('Prompt'), { target: { value: 'Summarize what moved today and what waits on me' } })
    fireEvent.change(screen.getByLabelText('At'), { target: { value: '07:30' } })
    fireEvent.click(screen.getByText('Save routine'))
    const saved = calls('scheduleRoutineSave')
    expect(saved.length).toBe(1)
    expect(saved[0]!.slice(0, 2)).toEqual(['orch', null])
    expect(saved[0]![2]).toEqual({
      kind: 'prompt',
      prompt: 'Summarize what moved today and what waits on me',
      cadence: expect.objectContaining({ kind: 'fixed', minute: 450, days: [1, 2, 3, 4, 5] }),
    })
  })

  it('fixed_and_interval_cadences_validate_before_save', async () => {
    render(<SchedulesPane />)
    fireEvent.click(await screen.findByText('New routine'))
    expect(saveable().disabled).toBe(true)
    fireEvent.change(screen.getByLabelText('Prompt'), { target: { value: 'Watch CI' } })
    expect(saveable().disabled).toBe(false)

    /* A fixed cadence needs a time of the day. */
    fireEvent.change(screen.getByLabelText('At'), { target: { value: '' } })
    expect(saveable().disabled).toBe(true)
    expect(screen.getByText(/a routine runs at a time of the day/)).toBeTruthy()
    fireEvent.change(screen.getByLabelText('At'), { target: { value: '07:30' } })
    for (const day of ['Tue', 'Wed', 'Thu', 'Fri']) fireEvent.click(screen.getByLabelText(day))
    fireEvent.click(screen.getByText('Save routine'))
    expect(calls('scheduleRoutineSave')[0]![2]).toEqual(expect.objectContaining({
      kind: 'prompt',
      cadence: expect.objectContaining({ kind: 'fixed', minute: 450, days: [1] }),
    }))

    /* An interval runs at least every five minutes. */
    fireEvent.click(screen.getByText('New routine'))
    fireEvent.change(screen.getByLabelText('Prompt'), { target: { value: 'Watch CI' } })
    fireEvent.change(screen.getByLabelText('Runs'), { target: { value: 'interval' } })
    fireEvent.change(screen.getByLabelText('Every'), { target: { value: '4' } })
    expect(saveable().disabled).toBe(true)
    expect(screen.getByText(/at least every 5 minutes/)).toBeTruthy()
    fireEvent.change(screen.getByLabelText('Every'), { target: { value: '5' } })
    fireEvent.click(screen.getByText('Save routine'))
    expect(calls('scheduleRoutineSave')[1]![2]).toEqual(expect.objectContaining({
      kind: 'prompt',
      cadence: { kind: 'interval', everyMinutes: 5 },
    }))

    /* Hours are minutes to the contract. */
    fireEvent.click(screen.getByText('New routine'))
    fireEvent.change(screen.getByLabelText('Prompt'), { target: { value: 'Watch CI' } })
    fireEvent.change(screen.getByLabelText('Runs'), { target: { value: 'interval' } })
    fireEvent.change(screen.getByLabelText('Every'), { target: { value: '2' } })
    fireEvent.change(screen.getByLabelText('Unit'), { target: { value: 'hours' } })
    fireEvent.click(screen.getByText('Save routine'))
    expect(calls('scheduleRoutineSave')[2]![2]).toEqual(expect.objectContaining({
      kind: 'prompt',
      cadence: { kind: 'interval', everyMinutes: 120 },
    }))
  })

  it('a_schedule_row_shows_next_run_daily_count_pending_retry_and_failure', async () => {
    render(<SchedulesPane />)
    const run = await row('Summarize the open pull requests')
    /* A free prompt routine keeps no zone on its row, so its next run reads
       in this window's zone: 09:00 in São Paulo, 12:00 on a runner in UTC.
       The time expected is the same instant, said in that zone. */
    const nextRun = formatDate(new Date(AT * 1000), { hour: '2-digit', minute: '2-digit' })
    expect(within(run).getByText((_, cell) => cell?.getAttribute('role') === 'cell' && cell.textContent.includes(nextRun))).toBeTruthy()
    expect(within(run).getByText(/12\/288 today/)).toBeTruthy()
    expect(within(run).getByText(/Pending, retrying/)).toBeTruthy()
    expect(within(run).getByText(/2 failed runs/)).toBeTruthy()
    const stopped = await row('Watch the builds')
    expect(within(stopped).getByText('Paused')).toBeTruthy()
    expect(within(stopped).getByText(/Stopped by the daily ceiling/)).toBeTruthy()
  })

  it('a_routine_prompt_cannot_exceed_sixteen_thousand_characters', async () => {
    render(<SchedulesPane />)
    fireEvent.click(await screen.findByText('New routine'))
    const box = screen.getByLabelText('Prompt') as HTMLTextAreaElement
    expect(box.maxLength).toBe(16000)
    fireEvent.change(box, { target: { value: 'a'.repeat(16001) } })
    expect(box.value).toHaveLength(16000)
    expect(screen.getByText('16000/16000')).toBeTruthy()
    expect(saveable().disabled).toBe(false)
  })
})
