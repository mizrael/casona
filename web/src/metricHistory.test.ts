import { describe, expect, it } from 'vitest'
import {
  DAY_MS, barValue, bucketCount, duration, localInput, metricBars, metricRange,
  ranges, resolution, validRange, type MetricHistory,
} from './metricHistory'

const now = Date.UTC(2026, 11, 15, 15, 42)
const history: MetricHistory = {
  days: 7, start: now - 120_000, end: now, step_ms: 30_000,
  series: [
    { source: 'linux', key: 'cpu_percent', points: [
      { index: 2, value: 10, peak: 25, covered_ms: 12_000 },
      { index: 0, value: 0, peak: 0, covered_ms: 30_000 },
      { index: 3, value: 0, peak: 0, covered_ms: 0 },
    ] },
    { source: 'core', key: 'dropped', points: [{ index: 0, value: 7, peak: 5, covered_ms: 30_000 }] },
    { source: 'tapo', key: 'dropped', points: [{ index: 0, value: 3, peak: 2, covered_ms: 30_000 }] },
    { source: 'tapo', key: 'peak', points: [{ index: 1, value: 4, peak: 9, covered_ms: 30_000 }] },
  ],
}

describe('performance ranges', () => {
  it('restores only supported presets and labels their durations', () => {
    expect(ranges.map((n) => duration(n * 1000))).toEqual(['10 min', '1 h', '24 h', '7 d'])
    for (const range of ranges) expect(metricRange({ range: String(range) }, now)).toEqual({ range })
    expect(metricRange({ range: '900' }, now)).toEqual({ range: 600 })
    expect(metricRange({}, now)).toEqual({ range: 600 })
  })

  it('round-trips local input and preserves custom milliseconds without client-side alignment or range', () => {
    expect(Date.parse(localInput(now))).toBe(now)
    const since = now - 73_123
    expect(metricRange({ range: '3600', since: String(since), until: String(now) }, now)).toEqual({ since, until: now })
  })

  it('enforces retention, ordering and a non-future end', () => {
    expect(validRange(now - DAY_MS, now, 1, now)).toBe(true)
    expect(validRange(now - DAY_MS - 1, now, 1, now)).toBe(false)
    expect(validRange(now, now, 1, now)).toBe(false)
    expect(validRange(now, now - 1, 1, now)).toBe(false)
    expect(validRange(now - 1, now + 1, 1, now)).toBe(false)
    expect(metricRange({ since: 'bad', until: String(now) }, now)).toEqual({ range: 600 })
  })
})

describe('performance bars', () => {
  it('places sparse bars by index, preserving measured zero, partial coverage and both gaps', () => {
    const chart = metricBars(history, 'linux', 'cpu_percent')
    expect(chart.bars.map((p) => p?.value)).toEqual([0, undefined, 10, undefined])
    expect(chart.bars[2]?.covered_ms).toBe(12_000)
    expect(chart).toMatchObject({ full: 1, gauge: true, max: 25 })
    expect(metricBars(history, 'offline', 'cpu_cores').bars).toEqual([null, null, null, null])
  })

  it('separates sources, retains counter totals and peaks, and charts maximum queue depth', () => {
    expect(metricBars(history, 'core', 'dropped').bars[0]).toMatchObject({ value: 7, peak: 5 })
    expect(metricBars(history, 'tapo', 'dropped')).toMatchObject({ max: 3, gauge: false })
    expect(metricBars(history, 'tapo', 'peak').bars[1]?.value).toBe(9)
    expect(barValue('sent_bytes', 2048)).toBe('2.0 KiB')
  })

  it('uses server-aligned edges and resolution, with a hard display bound', () => {
    expect(resolution(history)).toBe('4 × 30 s')
    expect(resolution({ ...history, start: now - 3600_000, step_ms: 300_000 })).toBe('12 × 5 min')
    expect(bucketCount({ ...history, start: now - DAY_MS })).toBe(120)
  })
})
