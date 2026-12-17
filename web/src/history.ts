import { ref, shallowRef, watch } from 'vue'
import { api, type Entity, type Event } from './api/client'
import { locale } from './i18n'
import { live } from './live'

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

export function chart(points: Point[], now: number, width = 600, height = 130, span = DAY, from?: number): ChartGeometry | null {
  if (points.length < 2) return null
  const values = points.map((p) => p.v)
  const min = Math.min(...values)
  const max = Math.max(...values)
  const pad = max === min ? 1 : (max - min) * 0.1
  const lo = min - pad
  const hi = max + pad
  const start = from ?? Math.max(now - span, points[0].t)
  const range = Math.max(now - start, 1)
  const x = (t: number) => (Math.max(0, t - start) / range) * width
  const y = (v: number) => height - ((v - lo) / (hi - lo)) * (height - 10)
  const coords = points.map((p) => `${x(p.t).toFixed(1)},${y(p.v).toFixed(1)}`)
  coords.push(`${width},${y(points[points.length - 1].v).toFixed(1)}`)
  const line = coords.join(' ')
  return { line, area: `0,${height} ${line} ${width},${height}`, min, max }
}

export function clock(t: number): string {
  return new Date(t).toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit' })
}

export function stamp(t: number, now = new Date()): string {
  const at = new Date(t)
  if (at.toDateString() === now.toDateString()) return clock(t)
  return `${at.toLocaleDateString(locale.value, { day: 'numeric', month: 'short' })} ${clock(t)}`
}

const MAX_LIVE = 500

function entityOf(e: Event): string | undefined {
  const data: unknown = e.data
  if (!data || typeof data !== 'object') return undefined
  const entity = (data as { entity?: unknown }).entity
  return typeof entity === 'string' ? entity : undefined
}

export function useHistory(ids: () => string[]) {
  const now = ref(Date.now())
  const events = shallowRef<Event[]>([])
  const extra = ref<Record<string, Change[]>>({})
  const seen = ref<Event[]>([])
  let token = 0

  async function load(key: string) {
    const mine = ++token
    now.value = Date.now()
    extra.value = {}
    seen.value = []
    const list = key ? await loadHistory(key, now.value) : []
    if (mine === token) events.value = list
  }

  watch(() => ids().join(','), load, { immediate: true })
  watch(
    () => ids().map((id) => {
      const e = live.entities.get(id)
      return e ? JSON.stringify([e.state, e.available]) : ''
    }),
    (values, old) => {
      ids().forEach((id, i) => {
        const e = live.entities.get(id)
        if (!e || !old || old[i] === undefined || old[i] === '' || values[i] === old[i]) return
        now.value = Date.now()
        const list = (extra.value[id] ??= [])
        list.push({ t: now.value, state: e.available ? e.state : null, source: '' })
        if (list.length > MAX_LIVE) list.splice(0, list.length - MAX_LIVE)
      })
    },
  )
  watch(
    () => live.event,
    (e) => {
      if (!e) return
      const id = entityOf(e)
      if (!id || !ids().includes(id) || events.value.some((x) => x.id === e.id)) return
      seen.value.push(e)
      if (seen.value.length > MAX_LIVE) seen.value.splice(0, seen.value.length - MAX_LIVE)
    },
  )

  function changesOf(id: string): Change[] {
    const stored = changes(events.value.filter((e) => entityOf(e) === id))
    return [...stored, ...(extra.value[id] ?? [])].filter((c) => c.t >= now.value - DAY)
  }

  function eventsOf(id: string): Event[] {
    return [...events.value, ...seen.value].filter((e) => entityOf(e) === id)
  }

  return { now, changesOf, eventsOf }
}
