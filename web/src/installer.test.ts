import { describe, expect, it } from 'vitest'
import { ageDays, installError, shortDigest, sourceHost } from './installer'

describe('installer helpers', () => {
  it('shows only the host of the effective source', () => {
    expect(sourceHost('https://raw.example.com:8443/acme/hello/compose.yml')).toBe('raw.example.com:8443')
    expect(sourceHost(null)).toBe('')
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
