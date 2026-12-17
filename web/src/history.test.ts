import { describe, expect, it } from 'vitest'
import type { Event } from './api/client'
import { DAY, changes, segments, stamp } from './history'
import { setpointsFor } from './kinds'

const ev = (time: number, state: unknown, available = true): Event => ({
  id: String(time),
  type: 'state.changed',
  source: 'plugin:p',
  time,
  depth: 0,
  data: { entity: 'd.s', old: null, new: { state, available } },
})

describe('history', () => {
  it('turns state events into changes and on/off segments', () => {
    const now = DAY * 10
    const list = changes([ev(now - DAY / 2, true), ev(now - DAY / 4, false, false), ev(now - DAY / 4 + 1, false)])
    expect(list.map((c) => c.state)).toEqual([true, null, false])
    const bars = segments(list, false, now)
    expect(bars[0]).toEqual({ on: false, share: 0.5 })
    expect(bars[1].on).toBe(true)
    expect(bars.reduce((a, b) => a + b.share, 0)).toBeCloseTo(1)
  })

  it('shows only the setpoints a thermostat mode uses', () => {
    expect([setpointsFor('off'), setpointsFor('heat'), setpointsFor('cool'), setpointsFor('auto')]).toEqual([[], ['heat'], ['cool'], ['heat', 'cool']])
  })
})

describe('segments before the first change', () => {
  it('treats unknown time as off', () => {
    const now = DAY * 10
    const bars = segments(changes([ev(now - DAY / 4, false)]), false, now)
    expect(bars.every((b) => !b.on)).toBe(true)
  })
})

describe('stamp', () => {
  it('shows the time for today and adds the day otherwise', () => {
    const now = new Date(2026, 11, 17, 15, 30)
    expect(stamp(new Date(2026, 11, 17, 15, 9).getTime(), now)).toBe('03:09 PM')
    expect(stamp(new Date(2026, 11, 16, 15, 9).getTime(), now)).toBe('Dec 16 03:09 PM')
  })
})
