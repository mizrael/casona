import { api, type Entity, type Event } from './api/client'

export const DAY = 24 * 60 * 60 * 1000

export interface Point {
  t: number
  v: number
}

export interface Change {
  t: number
  state: unknown
  source: string
}

export async function loadHistory(entity: string, now = Date.now()): Promise<Event[]> {
  const { data } = await api.GET('/events', { params: { query: { entity, since: now - DAY, limit: 1000 } } })
  return (data ?? []).slice().reverse()
}

export function changes(events: Event[]): Change[] {
  const out: Change[] = []
  for (const e of events) {
    if (e.type !== 'state.changed') continue
    const d = e.data as { old?: Entity | null; new?: Entity | null }
    if (!d.new) continue
    if (d.old && d.old.available === d.new.available && JSON.stringify(d.old.state) === JSON.stringify(d.new.state)) continue
    out.push({ t: e.time, state: d.new.available ? d.new.state : null, source: e.source })
  }
  return out
}

export function numericPoints(list: Change[], pick: (state: unknown) => unknown = (s) => s): Point[] {
  const out: Point[] = []
  for (const c of list) {
    const v = pick(c.state)
    if (typeof v === 'number' && Number.isFinite(v)) out.push({ t: c.t, v })
  }
  return out
}

export interface Segment {
  on: boolean
  share: number
}

export function segments(list: Change[], current: boolean, now: number, span = DAY): Segment[] {
  const start = now - span
  const relevant = list.filter((c) => c.t >= start && typeof c.state === 'boolean')
  let state = relevant.length > 0 ? false : current
  const before = list.filter((c) => c.t < start && typeof c.state === 'boolean')
  if (before.length > 0) state = before[before.length - 1].state as boolean
  const out: Segment[] = []
  let at = start
  for (const c of relevant) {
    if (c.t > at) out.push({ on: state, share: (c.t - at) / span })
    state = c.state as boolean
    at = c.t
  }
  if (now > at) out.push({ on: state, share: (now - at) / span })
  return out.filter((s) => s.share > 0)
}

export interface ChartGeometry {
  line: string
  area: string
  min: number
  max: number
}

export function chart(points: Point[], now: number, width = 600, height = 130, span = DAY): ChartGeometry | null {
  if (points.length < 2) return null
  const values = points.map((p) => p.v)
  const min = Math.min(...values)
  const max = Math.max(...values)
  const pad = max === min ? 1 : (max - min) * 0.1
  const lo = min - pad
  const hi = max + pad
  const start = Math.max(now - span, points[0].t)
  const range = Math.max(now - start, 1)
  const x = (t: number) => (Math.max(0, t - start) / range) * width
  const y = (v: number) => height - ((v - lo) / (hi - lo)) * (height - 10)
  const coords = points.map((p) => `${x(p.t).toFixed(1)},${y(p.v).toFixed(1)}`)
  coords.push(`${width},${y(points[points.length - 1].v).toFixed(1)}`)
  const line = coords.join(' ')
  return { line, area: `0,${height} ${line} ${width},${height}`, min, max }
}

export function clock(t: number): string {
  return new Date(t).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
}
