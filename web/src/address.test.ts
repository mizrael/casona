import { describe, expect, it } from 'vitest'
import { addressUrl, certLabel, cleanName, inputError, ipError, lanIp, privateIp, reachable, rebindLine, validName, validToken } from './address'

describe('address input', () => {
  it('accepts DuckDNS names with or without the suffix', () => {
    expect(cleanName(' Demo-1.DuckDNS.org ')).toBe('demo-1')
    expect(['demo', 'a', 'x-1'].every(validName)).toBe(true)
    expect(['', '-a', 'a-', 'a.b', 'a_b', 'a'.repeat(64)].some(validName)).toBe(false)
  })

  it('accepts only hyphenated UUID tokens', () => {
    expect(validToken('6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d')).toBe(true)
    expect(validToken('6c3a1f2e9b4d4e1a8f7c2d5e6a7b8c9d')).toBe(false)
    expect(validToken('x&ip=1')).toBe(false)
  })

  it('prefills only private IPv4 hosts', () => {
    expect(lanIp('192.168.1.20')).toBe('192.168.1.20')
    expect(['localhost', 'demo.duckdns.org', '8.8.8.8', '172.32.0.1', '10.0.0.256', '127.0.0.1'].map((h) => lanIp(h))).toEqual(['', '', '', '', '', ''])
  })

  it('skips Docker and VM addresses and falls back to the host hint', () => {
    expect(lanIp('172.20.0.1')).toBe('')
    expect(lanIp('192.168.65.3')).toBe('')
    expect(lanIp('localhost', '192.168.1.94')).toBe('192.168.1.94')
    expect(lanIp('192.168.1.94', '192.168.1.20')).toBe('192.168.1.94')
    expect(lanIp('localhost', null, undefined)).toBe('')
    expect(privateIp('10.1.2.3')).toBe(true)
  })
})

describe('input errors', () => {
  const token = '6c3a1f2e-9b4d-4e1a-8f7c-2d5e6a7b8c9d'

  it('names the first bad field', () => {
    expect(inputError('', '')).toEqual({ field: 'name', message: 'Enter the name' })
    expect(inputError('my home!', token)).toEqual({ field: 'name', message: 'Invalid name' })
    expect(inputError('demo', ' ')).toEqual({ field: 'token', message: 'Enter the token' })
    expect(inputError('demo', 'abc123')).toEqual({ field: 'token', message: 'Invalid token' })
    expect(inputError('Demo.duckdns.org', token)).toBeNull()
    expect(inputError('demo', null)).toBeNull()
    expect(inputError('', null)).toEqual({ field: 'name', message: 'Enter the name' })
  })

  it('wants a LAN IP', () => {
    expect(ipError('')).toEqual({ field: 'ip', message: 'Enter the LAN IP' })
    expect(ipError('8.8.8.8')).toEqual({ field: 'ip', message: 'Not a LAN IP' })
    expect(ipError('192.168.1.20')).toBeNull()
  })
})

describe('address output', () => {
  it('keeps the browser port and builds the rebind fix', () => {
    expect(addressUrl('demo', '8443')).toBe('https://demo.duckdns.org:8443')
    expect(addressUrl('demo', '')).toBe('https://demo.duckdns.org')
    expect(addressUrl('demo', '443')).toBe('https://demo.duckdns.org')
    expect(rebindLine('demo')).toBe('rebind-domain-ok=/demo.duckdns.org/')
  })

  it('shows the expiry with days left', () => {
    const now = Date.UTC(2026, 11, 12)
    expect(certLabel(now + 87 * 24 * 3600 * 1000 + 5, now)).toMatch(/ · 87 d$/)
    expect(certLabel(now - 1, now)).toMatch(/ · 0 d$/)
  })
})

describe('reachable', () => {
  const reply = (status: number, body: unknown) => (async () => new Response(JSON.stringify(body), { status })) as typeof fetch

  it('needs this Casona nonce', async () => {
    expect(await reachable('https://demo.duckdns.org', 'n1', 100, reply(200, { nonce: 'n1' }))).toBe(true)
    expect(await reachable('https://demo.duckdns.org', 'n1', 100, reply(200, { nonce: 'other' }))).toBe(false)
    expect(await reachable('https://demo.duckdns.org', 'n1', 100, reply(503, { nonce: 'n1' }))).toBe(false)
  })

  it('fails on network errors', async () => {
    const down = (async () => {
      throw new TypeError('Failed to fetch')
    }) as typeof fetch
    expect(await reachable('https://demo.duckdns.org', 'n1', 100, down)).toBe(false)
  })

  it('calls the ping without credentials or redirects', async () => {
    let seen: [RequestInfo | URL, RequestInit | undefined] | undefined
    const spy = (async (url: RequestInfo | URL, init?: RequestInit) => {
      seen = [url, init]
      return new Response('{}')
    }) as typeof fetch
    await reachable('https://demo.duckdns.org:8443', 'n1', 100, spy)
    expect(seen?.[0]).toBe('https://demo.duckdns.org:8443/api/v1/address/ping')
    expect(seen?.[1]).toMatchObject({ mode: 'cors', credentials: 'omit', redirect: 'error' })
  })
})
