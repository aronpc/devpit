import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { FileContents, Message } from '../gen/bindings'
import { DocPeek } from './DocPeek'
import { FilePane } from './FilePane'
import { Turn } from './Turn'

vi.mock('./TurnApps', () => ({ TurnApps: () => null }))
vi.mock('./TurnDelegations', () => ({ TurnDelegations: () => null }))
vi.mock('./revealLine', () => ({ useWantedLine: () => null }))
vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (token: string, scheme: string) => `${scheme}://localhost/${token}` }))

/* What `show` was asked to open, and the shell the panes read — swapped per
   test the way the window swaps projects. */
const opened: { where: string; tab: Record<string, unknown> }[] = []
const shell: { project: { id: string; orchestrator?: string | null } | null; [key: string]: unknown } = {
  project: null,
  active: null,
  show: (where: string, tab?: Record<string, unknown>): void => {
    opened.push({ where, tab: tab ?? {} })
  },
  close: (): void => {},
  markUnsaved: (): void => {},
}
vi.mock('./useShell', () => ({ useShell: () => shell }))

/* What each read answers, by the path it was asked for, and every call the
   RPCs took: the real `useFile` does the reading, only the backend is stood in. */
const answers = {
  byFullPath: {} as Record<string, FileContents>,
  byProjectPath: {} as Record<string, FileContents>,
  refused: {} as Record<string, string>,
}
/* Reads the test holds back, so a click can land while the answer is on its
   way: the panel then has a response for one path and a pending read for
   another. */
const held = new Map<string, (() => void)[]>()
const hold = (path: string): void => {
  held.set(path, [])
}
const letGo = (path: string): void => {
  for (const done of held.get(path) ?? []) done()
  held.delete(path)
}
const took = { pathRead: [] as string[][], fileRead: [] as unknown[][], fileWrite: [] as unknown[][], mediaOpen: [] as unknown[][] }
vi.mock('./live', () => ({
  ask: async (call: () => unknown): Promise<unknown> => call(),
  commands: {
    appInfo: () => ({ data: { statePath: '/home/me/.devpit/state.db' }, error: null, loading: false }),
    pathRead: (path: string) => (took.pathRead.push([path]), { data: answers.byFullPath[path] ?? null, error: null, loading: false }),
    fileRead: (projectId: string, worktreeId: string | null, path: string) => {
      took.fileRead.push([projectId, worktreeId, path])
      const answer = path in answers.refused
        ? { data: null, error: answers.refused[path], loading: false }
        : { data: answers.byProjectPath[path] ?? null, error: null, loading: false }
      const waiting = held.get(path)
      return waiting === undefined ? answer : new Promise((done) => waiting.push(() => done(answer)))
    },
    fileWrite: (...args: unknown[]) => (took.fileWrite.push(args), { data: { readAt: 2 }, error: null, loading: false }),
    mediaOpen: (projectId: string | null, path: string) => (took.mediaOpen.push([projectId, path]), { data: 'tok1', error: null, loading: false }),
  },
}))

beforeEach(() => {
  opened.length = 0
  held.clear()
  for (const one of Object.values(took)) one.length = 0
  for (const list of [answers.byFullPath, answers.byProjectPath, answers.refused]) {
    for (const key of Object.keys(list)) delete list[key]
  }
  shell.project = null
  vi.stubGlobal('matchMedia', () => ({ matches: true }))
})
afterEach(() => {
  cleanup()
  localStorage.clear()
  vi.unstubAllGlobals()
})

const answer = (text: string): Message =>
  ({ id: 'a1', turnId: 't1', role: 'assistant', parts: [{ kind: 'text', text, parent: null }], createdAt: 1_700_000_000, streaming: false, ended: { at: 1_700_000_081, stopReason: 'end_turn', isError: false } }) as Message

const contents = (path: string, over: Partial<FileContents> = {}): FileContents => ({
  path,
  fullPath: path,
  text: `# ${path}`,
  notShown: null,
  bytes: 40,
  readAt: 1,
  kind: 'markdown',
  dataUrl: null,
  ...over,
})

/* The conversation with the pane that reads beside it, as the chat pane
   assembles them: a clicked path opens in the peek, never over the chat. */
function Beside({ message, folder }: { message: Message; folder: string | null }): React.JSX.Element {
  const [peek, setPeek] = useState<string | null>(null)
  return (
    <>
      <Turn message={message} folder={folder} onOpen={setPeek} />
      {peek && <DocPeek path={peek} onOpen={setPeek} onClose={() => setPeek(null)} />}
    </>
  )
}

/* The peek measures the pane it lands in, so it needs one with a width. */
function inPane(ui: React.ReactElement): ReturnType<typeof render> {
  const pane = document.createElement('div')
  Object.defineProperty(pane, 'clientWidth', { value: 1400 })
  document.body.appendChild(pane)
  return render(ui, { container: pane })
}

const ORCHESTRATOR = { id: 'orch', orchestrator: 'acc' }
const ARTIFACT = '/home/me/.devpit/artifacts/alpha'

describe('a ~/ path clicked in the conversation', () => {
  it("#5622 opens the link and the backticked path by the person's home folder, never joined onto the conversation's folder", async () => {
    shell.project = { id: 'p' }
    answers.byFullPath['/home/me/notes.md'] = contents('/home/me/notes.md')
    answers.byFullPath['/home/me/shot.png'] = contents('/home/me/shot.png')
    inPane(<Beside message={answer('See [the notes](~/notes.md) and `~/shot.png` too.')} folder="/w/card" />)
    fireEvent.click(screen.getByRole('button', { name: 'the notes' }))
    await waitFor(() => expect(took.pathRead).toContainEqual(['/home/me/notes.md']))
    fireEvent.click(screen.getByRole('button', { name: '~/shot.png' }))
    await waitFor(() => expect(took.pathRead).toEqual([['/home/me/notes.md'], ['/home/me/shot.png']]))
    expect(JSON.stringify(took.pathRead)).not.toContain('/w/card')
    expect(took.fileRead).toEqual([])
  })
})

describe("a relative path in an orchestrator's conversation", () => {
  it('#5623 reaches the orchestrator\'s own file.read as written, not joined onto its checkout', async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/plan.md'] = contents('docs/plan.md')
    inPane(<Beside message={answer('The plan is [here](docs/plan.md).')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'here' }))
    await waitFor(() => expect(took.fileRead).toEqual([['orch', null, 'docs/plan.md']]))
    expect(took.pathRead).toEqual([])
  })

  it("#5623 still opens an absolute path as it is, even in an orchestrator's conversation", async () => {
    shell.project = ORCHESTRATOR
    answers.byFullPath['/w/other/notes.md'] = contents('/w/other/notes.md')
    inPane(<Beside message={answer('See [the notes](/w/other/notes.md).')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'the notes' }))
    await waitFor(() => expect(took.pathRead).toEqual([['/w/other/notes.md']]))
  })

  it("#5623 still joins a relative path onto the folder in a common project's conversation", async () => {
    shell.project = { id: 'p' }
    answers.byFullPath['/w/card/docs/plan.md'] = contents('/w/card/docs/plan.md')
    inPane(<Beside message={answer('The plan is [here](docs/plan.md).')} folder="/w/card" />)
    fireEvent.click(screen.getByRole('button', { name: 'here' }))
    await waitFor(() => expect(took.pathRead).toEqual([['/w/card/docs/plan.md']]))
    expect(took.fileRead).toEqual([])
  })

  it('#5623 still resolves a link against the document open in the pane, beside that document', async () => {
    shell.project = { id: 'p' }
    answers.byFullPath['/w/card/docs/a.md'] = contents('/w/card/docs/a.md', { text: 'See [b](./b.md).' })
    answers.byFullPath['/w/card/docs/b.md'] = contents('/w/card/docs/b.md')
    inPane(<Beside message={answer('Open [a](docs/a.md).')} folder="/w/card" />)
    fireEvent.click(screen.getByRole('button', { name: 'a' }))
    await waitFor(() => screen.getByRole('button', { name: 'b' }))
    fireEvent.click(screen.getByRole('button', { name: 'b' }))
    await waitFor(() => expect(took.pathRead).toEqual([['/w/card/docs/a.md'], ['/w/card/docs/b.md']]))
  })

  it("still opens a backticked path in that document as the project's file, never beside the document", async () => {
    shell.project = { id: 'p' }
    answers.byFullPath['/w/card/docs/a.md'] = contents('/w/card/docs/a.md', { text: 'See `src/x.ts`.' })
    answers.byProjectPath['src/x.ts'] = contents('src/x.ts', { text: 'x', kind: 'text' })
    inPane(<Beside message={answer('Open [a](docs/a.md).')} folder="/w/card" />)
    fireEvent.click(screen.getByRole('button', { name: 'a' }))
    fireEvent.click(await screen.findByRole('button', { name: 'src/x.ts' }))
    await waitFor(() => expect(took.fileRead).toEqual([['p', null, 'src/x.ts']]))
    expect(took.pathRead).toEqual([['/w/card/docs/a.md']])
  })
})

describe('an artifact the read found in a linked project', () => {
  it('#5624 opens the tab by the path the read returned, read-only, and nothing is written to the orchestrator', async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/notes.txt'] = contents(`${ARTIFACT}/docs/notes.txt`, { text: 'the artifact', kind: 'text' })
    answers.byFullPath[`${ARTIFACT}/docs/notes.txt`] = contents(`${ARTIFACT}/docs/notes.txt`, { text: 'the artifact', kind: 'text' })
    inPane(<Beside message={answer('Saved `docs/notes.txt`.')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'docs/notes.txt' }))
    await waitFor(() => expect(took.fileRead).toEqual([['orch', null, 'docs/notes.txt']]))
    fireEvent.click(await screen.findByRole('button', { name: 'Open as a tab' }))
    const tab = opened.at(-1)!.tab
    expect(tab.path).toBe(`${ARTIFACT}/docs/notes.txt`)
    cleanup()
    inPane(<FilePane tab={{ ...tab, kind: 'file' } as never} />)
    const field = (await screen.findByRole('textbox')) as HTMLTextAreaElement
    expect(field.value).toBe('the artifact')
    expect(field.readOnly).toBe(true)
    expect(took.fileWrite).toEqual([])
  })

  it('#5746 opens no tab while the read is out, then the returned path, read-only, and no write reaches the orchestrator', async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/notes.txt'] = contents(`${ARTIFACT}/docs/notes.txt`, { text: 'the artifact', kind: 'text' })
    answers.byFullPath[`${ARTIFACT}/docs/notes.txt`] = contents(`${ARTIFACT}/docs/notes.txt`, { text: 'the artifact', kind: 'text' })
    inPane(<Beside message={answer('Saved `docs/notes.txt`.')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'docs/notes.txt' }))
    /* Still the same tick: the read has not answered, so there is no answer
       to open a tab by and no button to open one with. */
    expect(screen.queryByRole('button', { name: 'Open as a tab' })).toBeNull()
    expect(opened).toEqual([])
    await waitFor(() => expect(took.fileRead).toEqual([['orch', null, 'docs/notes.txt']]))
    fireEvent.click(await screen.findByRole('button', { name: 'Open as a tab' }))
    const tab = opened.at(-1)!.tab
    expect(tab.path).toBe(`${ARTIFACT}/docs/notes.txt`)
    cleanup()
    inPane(<FilePane tab={{ ...tab, kind: 'file' } as never} />)
    const field = (await screen.findByRole('textbox')) as HTMLTextAreaElement
    expect(field.readOnly).toBe(true)
    fireEvent.change(field, { target: { value: 'tampered' } })
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull()
    expect(took.fileWrite).toEqual([])
  })

  it("#5747 opens a link in a linked project's document beside the returned path, not the orchestrator's root", async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/a.md'] = contents(`${ARTIFACT}/docs/a.md`, { text: 'See [b](./b.md).' })
    answers.byFullPath[`${ARTIFACT}/docs/b.md`] = contents(`${ARTIFACT}/docs/b.md`)
    inPane(<Beside message={answer('Open [a](docs/a.md).')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'a' }))
    fireEvent.click(await screen.findByRole('button', { name: 'b' }))
    await waitFor(() => expect(took.pathRead).toEqual([[`${ARTIFACT}/docs/b.md`]]))
    expect(took.fileRead).toEqual([['orch', null, 'docs/a.md']])
  })

  it('#5624 streams the artifact\'s media by that path, outside every project', async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['video/clip.mp4'] = contents(`${ARTIFACT}/video/clip.mp4`, { kind: 'video', text: null, bytes: 5_000_000 })
    answers.byFullPath[`${ARTIFACT}/video/clip.mp4`] = contents(`${ARTIFACT}/video/clip.mp4`, { kind: 'video', text: null, bytes: 5_000_000 })
    inPane(<Beside message={answer('Recorded `video/clip.mp4`.')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'video/clip.mp4' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open as a tab' }))
    const tab = opened.at(-1)!.tab
    expect(tab.path).toBe(`${ARTIFACT}/video/clip.mp4`)
    cleanup()
    inPane(<FilePane tab={{ ...tab, kind: 'file' } as never} />)
    await waitFor(() => expect(took.mediaOpen).toEqual([[null, `${ARTIFACT}/video/clip.mp4`]]))
  })

  it("#5761 opens a relative link in a linked artifact's tab beside the document, read-only, never the orchestrator's homonym", async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/a.md'] = contents(`${ARTIFACT}/docs/a.md`, { text: 'See [b](./b.md).' })
    answers.byFullPath[`${ARTIFACT}/docs/a.md`] = contents(`${ARTIFACT}/docs/a.md`, { text: 'See [b](./b.md).' })
    answers.byFullPath[`${ARTIFACT}/docs/b.md`] = contents(`${ARTIFACT}/docs/b.md`, { text: 'the neighbor', kind: 'text' })
    inPane(<Beside message={answer('Open [a](docs/a.md).')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'a' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Open as a tab' }))
    const tab = opened.at(-1)!.tab
    expect(tab.path).toBe(`${ARTIFACT}/docs/a.md`)
    cleanup()
    inPane(<FilePane tab={{ ...tab, kind: 'file' } as never} />)
    fireEvent.click(await screen.findByRole('button', { name: 'b' }))
    expect(opened.at(-1)!.tab).toEqual({ id: `file:${ARTIFACT}/docs/b.md`, path: `${ARTIFACT}/docs/b.md` })
    cleanup()
    inPane(<FilePane tab={{ ...opened.at(-1)!.tab, kind: 'file' } as never} />)
    const field = (await screen.findByRole('textbox')) as HTMLTextAreaElement
    expect(field.value).toBe('the neighbor')
    expect(field.readOnly).toBe(true)
    expect(took.pathRead).toEqual([[`${ARTIFACT}/docs/a.md`], [`${ARTIFACT}/docs/b.md`]])
    expect(took.fileRead).toEqual([['orch', null, 'docs/a.md']])
    expect(took.fileWrite).toEqual([])
  })
})

describe('a relative tab the read answered from a linked artifact', () => {
  it('is read-only, and nothing is written to the orchestrator', async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/notes.txt'] = contents(`${ARTIFACT}/docs/notes.txt`, { text: 'the artifact', kind: 'text' })
    inPane(<FilePane tab={{ id: 'file:docs/notes.txt', kind: 'file', path: 'docs/notes.txt', title: 'notes.txt' } as never} />)
    const field = (await screen.findByRole('textbox')) as HTMLTextAreaElement
    expect(field.value).toBe('the artifact')
    expect(field.readOnly).toBe(true)
    expect(took.fileWrite).toEqual([])
  })

  it("opens its document's links beside the artifact, not at the orchestrator's root", async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/a.md'] = contents(`${ARTIFACT}/docs/a.md`, { text: 'See [b](./b.md).' })
    inPane(<FilePane tab={{ id: 'file:docs/a.md', kind: 'file', path: 'docs/a.md', title: 'a.md' } as never} />)
    fireEvent.click(await screen.findByRole('button', { name: 'b' }))
    expect(opened.at(-1)!.tab).toEqual({ id: `file:${ARTIFACT}/docs/b.md`, path: `${ARTIFACT}/docs/b.md` })
  })
})

describe('the peek asked for a second file', () => {
  it('#5760 opens no tab of the file read before it while the second read is out, then the tab of what that read returned', async () => {
    shell.project = ORCHESTRATOR
    answers.byProjectPath['docs/a.md'] = contents('docs/a.md', { text: 'A' })
    answers.byProjectPath['docs/b.md'] = contents(`${ARTIFACT}/docs/b.md`, { text: 'B' })
    hold('docs/b.md')
    inPane(<Beside message={answer('Open [a](docs/a.md) and [b](docs/b.md).')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'a' }))
    await screen.findByRole('button', { name: 'Open as a tab' })
    fireEvent.click(screen.getByRole('button', { name: 'b' }))
    /* The second read is held: what the panel shows belongs to the path asked
       for now, so there is no tab of the file before it and nothing to write. */
    await waitFor(() => expect(took.fileRead).toEqual([['orch', null, 'docs/a.md'], ['orch', null, 'docs/b.md']]))
    expect(screen.queryByRole('button', { name: 'Open as a tab' })).toBeNull()
    expect(opened).toEqual([])
    expect(took.fileWrite).toEqual([])
    letGo('docs/b.md')
    fireEvent.click(await screen.findByRole('button', { name: 'Open as a tab' }))
    expect(opened.at(-1)!.tab.path).toBe(`${ARTIFACT}/docs/b.md`)
  })
})

describe("a markdown tab's preview", () => {
  it('#5748 opens ./b.md as the b.md tab, as before the conversation opened links as written', async () => {
    shell.project = { id: 'p' }
    answers.byProjectPath['docs/a.md'] = contents('docs/a.md', { text: 'See [b](./b.md).' })
    inPane(<FilePane tab={{ id: 'file:docs/a.md', kind: 'file', path: 'docs/a.md', title: 'a.md' } as never} />)
    fireEvent.click(await screen.findByRole('button', { name: 'b' }))
    expect(opened).toEqual([{ where: 'file', tab: { id: 'file:b.md', path: 'b.md' } }])
  })
})

describe('the error a read comes back with', () => {
  it('#5625 shows in the pane beside the chat, with every path that was tried', async () => {
    shell.project = ORCHESTRATOR
    answers.refused['docs/nowhere.md'] = `docs/nowhere.md was not found in this project or in the linked ones: /w/orch/docs/nowhere.md, ${ARTIFACT}/docs/nowhere.md`
    inPane(<Beside message={answer('See `docs/nowhere.md`.')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'docs/nowhere.md' }))
    const note = await screen.findByText(/was not found in this project/)
    expect(note.textContent).toContain('/w/orch/docs/nowhere.md')
    expect(note.textContent).toContain(`${ARTIFACT}/docs/nowhere.md`)
    expect(took.pathRead).toEqual([])
  })

  it('#5762 leaves no open-as-a-tab button once the read comes back refused', async () => {
    shell.project = ORCHESTRATOR
    answers.refused['docs/nowhere.md'] = 'docs/nowhere.md was not found in this project or in the linked ones'
    inPane(<Beside message={answer('See `docs/nowhere.md`.')} folder="/w/orch" />)
    fireEvent.click(screen.getByRole('button', { name: 'docs/nowhere.md' }))
    await screen.findByText(/was not found/)
    expect(screen.queryByRole('button', { name: 'Open as a tab' })).toBeNull()
  })
})
