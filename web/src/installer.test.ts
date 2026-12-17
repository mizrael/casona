import { describe, expect, it } from 'vitest'
import { ageDays, installError, shortDigest, sourceParts } from './installer'

describe('installer helpers', () => {
  it('splits the effective source into host and path', () => {
    expect(sourceParts('https://raw.example.com/acme/hello/compose.yml')).toEqual({ host: 'raw.example.com', path: 'acme/hello/compose.yml' })
    expect(sourceParts(null)).toEqual({ host: '', path: '' })
  })

  it('shortens the digest to twelve hex characters', () => {
    expect(shortDigest(`sha256:${'ab'.repeat(32)}`)).toBe('sha256:abababababab')
  })

  it('counts database age in whole days and ignores bad dates', () => {
    const now = Date.parse('2026-12-17T12:00:00Z')
    expect(ageDays('2026-12-09T00:00:00Z', now)).toBe(8)
    expect(ageDays('2026-12-18T00:00:00Z', now)).toBe(0)
    expect(ageDays('soon', now)).toBeNull()
    expect(ageDays(null, now)).toBeNull()
  })

  it('maps server codes to messages and unknown ones to a generic error', () => {
    expect(installError({ error: 'has_connections' })).toBe('Remove the connections of this integration first')
    expect(installError('not_pinned')).toBe('The image must be pinned by digest')
    expect(installError({ error: '<script>' })).toBe('Error')
    expect(installError(undefined)).toBe('Error')
  })
})
