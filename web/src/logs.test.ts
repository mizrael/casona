import { describe, expect, it } from 'vitest'
import type { LogEntry } from './api/client'
import { bytes, fields, raw, uptime } from './logs'

const base: LogEntry = {
  id: 7,
  time: Date.UTC(2026, 11, 11, 13, 5, 1),
  plugin: 'mysa',
  version: null,
  entry: null,
  entry_name: null,
  device: null,
  device_name: null,
  source: 'plugin',
  level: 'error',
  message: 'Command set_mode failed on Basement bathroom: mode not supported',
  reason: null,
  code: null,
  correlation: null,
  details: null,
}

describe('log fields', () => {
  it('shows only rows that have a value', () => {
    expect(fields(base).map((f) => [f.label, f.value])).toEqual([['Integration', 'Mysa']])
  })

  it('reads command, reason, code and uptime', () => {
    const entry: LogEntry = {
      ...base,
      version: '0.1.0',
      entry_name: 'Demo Home',
      device_name: 'Basement bathroom',
      reason: 'unsupported',
      code: 'mode_not_supported',
      details: { command: 'set_mode', args: { mode: 'cool' }, source: 'user:1', uptime_s: 12407 },
    }
    expect(fields(entry).map((f) => [f.label, f.value])).toEqual([
      ['Integration', 'Mysa · v0.1.0'],
      ['Connection', 'Demo Home'],
      ['Device', 'Basement bathroom'],
      ['Command', 'set_mode · cool'],
      ['Reason', 'Not supported'],
      ['Code', 'mode_not_supported'],
      ['Uptime', '3 h 26 min'],
    ])
  })

  it('formats uptime', () => {
    expect([uptime(40), uptime(300), uptime(7200)]).toEqual(['40 s', '5 min', '2 h'])
  })
})

describe('raw', () => {
  it('is the entry without id or empty fields, with an ISO time and its byte size', () => {
    const text = raw({ ...base, code: 'x', details: { user: 'é' } })
    expect(JSON.parse(text)).toEqual({
      time: '2026-12-11T13:05:01.000Z',
      plugin: 'mysa',
      source: 'plugin',
      level: 'error',
      message: base.message,
      code: 'x',
      details: { user: 'é' },
    })
    expect(bytes('é')).toBe(2)
  })
})
