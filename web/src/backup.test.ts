import { afterEach, describe, expect, it } from 'vitest'
import type { Schemas } from './api/client'
import { TILES, base64, errorsIn, exportName, fileName, issueView, size, strength, word } from './backup'
import { setLang } from './i18n'

describe('strength', () => {
  it('matches the server minimum, then grows with length', () => {
    expect(strength('')).toBe(0)
    expect(strength('short phrase')).toBe(1)
    expect(strength('abababababababababab')).toBe(1)
    expect(strength('copper kettle ha')).toBe(2)
    expect(strength('copper kettle harbour')).toBe(3)
    expect(strength('copper kettle harbour lamp oak')).toBe(4)
  })
})

describe('fileName', () => {
  it('reads a safe name from the header, else falls back', () => {
    expect(fileName('attachment; filename="casona-2026-12-12.casona"', 'x')).toBe('casona-2026-12-12.casona')
    expect(fileName('attachment; filename="../evil"', 'x')).toBe('x')
    expect(fileName(null, 'x')).toBe('x')
  })
})

describe('formatting', () => {
  it('names exports by local date and sizes files', () => {
    expect(exportName(new Date(2026, 10, 28, 9).getTime())).toBe('casona-2026-11-28.casona')
    expect(size(18 * 1024)).toBe('18 KB')
    expect(size(100)).toBe('1 KB')
    expect(size(3 * 1024 * 1024)).toBe('3.0 MB')
    expect(word(1, 'user', 'users')).toBe('user')
    expect(word(2, 'user', 'users')).toBe('users')
  })

  it('base64-encodes files in chunks', async () => {
    const bytes = new Uint8Array(70000).map((_, i) => i % 256)
    const encoded = await base64(new Blob([bytes]))
    expect(Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0))).toEqual(bytes)
  })
})

describe('import report', () => {
  afterEach(() => setLang('en'))
  const counts = { users: 1, tokens: 0, rooms: 2, dashboards: 1, automations: 0, connections: 0, settings: 3 }
  const issues: Schemas['BackupIssue'][] = [
    { level: 'warning', section: 'file', reason: 'newer', name: null },
    { level: 'warning', section: 'devices', reason: 'unknown_fields', name: 'always_on, snapshot_minutes' },
    { level: 'error', section: 'rooms', reason: 'invalid', name: null },
    { level: 'error', section: 'devices', reason: 'duplicate', name: 'Lamp' },
    { level: 'warning', section: 'settings', reason: 'home_auto', name: null },
  ]
  const file = { created: 0, version: '0.1.4', format: 9, supported: 7, counts, issues, more: 0 }

  it('names each issue with icons and short text', () => {
    expect(issues.map((i) => issueView(i, file))).toEqual([
      { icon: 'file', title: 'Newer backup', detail: 'v0.1.4 · format 9 · this reads up to 7', mono: false },
      { icon: 'devices', title: 'always_on, snapshot_minutes', detail: 'Fields skipped', mono: true },
      { icon: 'house', title: 'rooms', detail: 'Skipped · not valid', mono: false },
      { icon: 'devices', title: 'Lamp', detail: 'Skipped · duplicate', mono: false },
      { icon: 'sliders', title: 'Home', detail: 'Home → Auto', mono: false },
    ])
    setLang('it')
    expect(issueView(issues[0], file).detail).toBe('v0.1.4 · formato 9 · questa legge fino al 7')
  })

  it('counts errors on the tile that holds their section', () => {
    const missing = Object.fromEntries(TILES.map((tile) => [tile.count, errorsIn(issues, tile.sections)]))
    expect(missing).toEqual({ users: 0, rooms: 1, dashboards: 0, automations: 0, connections: 0, tokens: 0, settings: 1 })
  })
})
