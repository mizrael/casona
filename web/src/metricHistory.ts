import type { LocationQuery } from 'vue-router'
import type { Schemas } from './api/client'
import { locale, t } from './i18n'
import { formatMetric, MIB } from './metrics'

export type MetricHistory = Schemas['MetricHistory']
export const ranges = [600, 3600, 86400, 604800] as const
export type RangeSeconds = typeof ranges[number]
export type MetricRange = { range: RangeSeconds } | { since: number; until: number }
export const DAY_MS = 86_400_000

export function validRange(since: number, until: number, days: number, now: number) {
  return Number.isSafeInteger(since) && Number.isSafeInteger(until)
    && since >= now - days * DAY_MS && since < until && until <= now
}

export function metricRange(query: LocationQuery, now = Date.now()): MetricRange {
  const since = Number(query.since)
  const until = Number(query.until)
  if (typeof query.since === 'string' && typeof query.until === 'string' && validRange(since, until, 30, now)) {
    return { since, until }
  }
  return { range: ranges.find((seconds) => String(seconds) === query.range) ?? 600 }
}

export function localInput(ms: number) {
  const date = new Date(ms)
  return new Date(ms - date.getTimezoneOffset() * 60_000).toISOString().slice(0, 16)
}

export function localTime(ms: number, date = true) {
  return new Date(ms).toLocaleString(locale.value, {
    ...(date ? { month: 'short', day: 'numeric' } : {}),
    hour: '2-digit', minute: '2-digit', second: ms % 60_000 ? '2-digit' : undefined,
  })
}

export function duration(ms: number) {
  if (ms % DAY_MS === 0 && ms > DAY_MS) return t('common.days', { n: ms / DAY_MS })
  if (ms >= 3600_000 && ms % 3600_000 === 0) return `${ms / 3600_000} h`
  if (ms >= 60_000 && ms % 60_000 === 0) return `${ms / 60_000} min`
  return `${ms / 1000} s`
}

export function bucketCount(history: MetricHistory) {
  if (history.step_ms <= 0) return 0
  return Math.min(120, Math.max(0, Math.ceil((history.end - history.start) / history.step_ms)))
}

export function resolution(history: MetricHistory) {
  return `${bucketCount(history)} × ${duration(history.step_ms)}`
}

export function metricBars(history: MetricHistory, source: string, key: string) {
  const series = history.series.find((s) => s.source === source && s.key === key)
  const bars = Array<Schemas['MetricBar'] | null>(bucketCount(history)).fill(null)
  for (const point of series?.points ?? []) {
    if (point.index >= 0 && point.index < bars.length && point.covered_ms > 0) {
      bars[point.index] = key === 'peak' ? { ...point, value: point.peak } : point
    }
  }
  const gauge = ['cpu_cores', 'cpu_percent', 'used_bytes', 'memory_bytes'].includes(key)
  const full = bars.filter((p) => p && p.covered_ms >= history.step_ms).length
  const max = Math.max(0, ...bars.map((p) => p ? Math.max(p.value, gauge ? p.peak : 0) : 0))
  return { bars, gauge, full, max }
}

export function barValue(key: string, value: number) {
  switch (key) {
    case 'cpu_percent': return `${formatMetric(value, 1)}%`
    case 'cpu_cores': return `${formatMetric(value, 2)} ${t('metrics.cores')}`
    case 'used_bytes': return `${formatMetric(value / 1024 ** 3, 2)} GiB`
    case 'memory_bytes': return `${formatMetric(value / MIB, 1)} MiB`
    case 'sent_bytes': return `${formatMetric(value / 1024, 1)} KiB`
    default: return formatMetric(value)
  }
}
