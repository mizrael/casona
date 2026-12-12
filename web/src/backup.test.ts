import { describe, expect, it } from 'vitest'
import { base64, exportName, fileName, size, strength, word } from './backup'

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
