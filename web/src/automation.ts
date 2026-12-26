import type { AutomationBody, Schemas } from './api/client'
import { t } from './i18n'
import { MODE_LABELS, type Mode } from './kinds'

export type WhenDraft =
  | { kind: 'threshold'; entity: string; field: string | null; dir: 'above' | 'below'; value: number }
  | { kind: 'onoff'; entity: string; on: boolean }
  | { kind: 'event'; type: string }
  | { kind: 'time'; at: string }

export type IfDraft = { kind: 'always' } | { kind: 'between'; after: string; before: string } | { kind: 'onoff'; entity: string; on: boolean }

export type DoDraft =
  | { kind: 'switch'; entity: string; on: boolean }
  | { kind: 'mode'; entity: string; mode: Mode }
  | { kind: 'press'; entity: string }

export interface Draft {
  name: string
  enabled: boolean
  when: WhenDraft
  onlyIf: IfDraft
  act: DoDraft
}

export function idFromName(name: string): string {
  return name
    .normalize('NFKD')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 64)
}

export function nameFromId(id: string): string {
  const words = id.replace(/_/g, ' ')
  return words.charAt(0).toUpperCase() + words.slice(1)
}

function whenBody(w: WhenDraft): Schemas['When'] {
  switch (w.kind) {
    case 'threshold':
      return { state: w.entity, ...(w.field ? { field: w.field } : {}), [w.dir]: w.value }
    case 'onoff':
      return { state: w.entity, to: w.on }
    case 'event':
      return { event: w.type }
    case 'time':
      return { time: w.at }
  }
}

function ifBody(c: IfDraft): Schemas['If'] | undefined {
  switch (c.kind) {
    case 'always':
      return undefined
    case 'between':
      return { time: { after: c.after, before: c.before } }
    case 'onoff':
      return { state: c.entity, to: c.on }
  }
}

function doBody(d: DoDraft): Schemas['Do'] {
  switch (d.kind) {
    case 'switch':
      return { command: d.entity, name: d.on ? 'turn_on' : 'turn_off' }
    case 'mode':
      return { command: d.entity, name: 'set_mode', data: { mode: d.mode } }
    case 'press':
      return { command: d.entity, name: 'press' }
  }
}

export function toBody(draft: Draft): AutomationBody {
  const condition = ifBody(draft.onlyIf)
  return { when: whenBody(draft.when), ...(condition ? { if: condition } : {}), do: [doBody(draft.act)], enabled: draft.enabled }
}

const keys = (o: object) => Object.keys(o).sort().join(',')

function whenDraft(w: Schemas['When']): WhenDraft | null {
  if (w.time && keys(w) === 'time') return { kind: 'time', at: w.time }
  if (w.event && keys(w) === 'event') return { kind: 'event', type: w.event }
  if (!w.state) return null
  if (typeof w.to === 'boolean' && keys(w) === 'state,to') return { kind: 'onoff', entity: w.state, on: w.to }
  const field = w.field ?? null
  const rest = Object.keys(w).filter((k) => k !== 'field').sort().join(',')
  if (typeof w.above === 'number' && rest === 'above,state')
    return { kind: 'threshold', entity: w.state, field, dir: 'above', value: w.above }
  if (typeof w.below === 'number' && rest === 'below,state')
    return { kind: 'threshold', entity: w.state, field, dir: 'below', value: w.below }
  return null
}

function ifDraft(c: Schemas['If'] | null | undefined): IfDraft | null {
  if (!c) return { kind: 'always' }
  if (c.time && keys(c) === 'time' && c.time.after && c.time.before)
    return { kind: 'between', after: c.time.after, before: c.time.before }
  if (c.state && typeof c.to === 'boolean' && keys(c) === 'state,to') return { kind: 'onoff', entity: c.state, on: c.to }
  return null
}

function doDraft(steps: Schemas['Do'][]): DoDraft | null {
  if (steps.length !== 1) return null
  const [d] = steps
  if (!d.command || !d.name) return null
  const data = d.data as Record<string, unknown> | null | undefined
  const empty = !data || Object.keys(data).length === 0
  if ((d.name === 'turn_on' || d.name === 'turn_off') && empty) return { kind: 'switch', entity: d.command, on: d.name === 'turn_on' }
  if (d.name === 'press' && empty) return { kind: 'press', entity: d.command }
  if (d.name === 'set_mode' && data && keys(data) === 'mode') return { kind: 'mode', entity: d.command, mode: data.mode as Mode }
  return null
}

export function fromBody(id: string, body: AutomationBody): Draft | null {
  const when = whenDraft(body.when)
  const onlyIf = ifDraft(body.if)
  const act = doDraft(body.do)
  if (!when || !onlyIf || !act) return null
  return { name: nameFromId(id), enabled: body.enabled ?? true, when, onlyIf, act }
}

function whenText(w: WhenDraft, name: (entity: string) => string): string {
  switch (w.kind) {
    case 'time':
      return t('auto.at', { time: w.at })
    case 'event':
      return t('auto.event', { name: w.type })
    case 'onoff':
      return t(w.on ? 'auto.turnsOn' : 'auto.turnsOff', { name: name(w.entity) })
    case 'threshold':
      return t(w.dir === 'above' ? 'auto.above' : 'auto.below', { name: name(w.entity), value: w.value })
  }
}

function ifText(c: IfDraft, name: (entity: string) => string): string {
  switch (c.kind) {
    case 'always':
      return ''
    case 'between':
      return t('auto.between', { from: c.after, to: c.before })
    case 'onoff':
      return t(c.on ? 'auto.whileOn' : 'auto.whileOff', { name: name(c.entity) })
  }
}

function doText(d: DoDraft, name: (entity: string) => string): string {
  switch (d.kind) {
    case 'switch':
      return t(d.on ? 'auto.turnOn' : 'auto.turnOff', { name: name(d.entity) })
    case 'press':
      return t('auto.press', { name: name(d.entity) })
    case 'mode':
      return t('auto.mode', { name: name(d.entity), mode: t(MODE_LABELS[d.mode]) })
  }
}

export function sentence(body: AutomationBody, name: (entity: string) => string): string {
  const when = whenDraft(body.when)
  const onlyIf = ifDraft(body.if)
  const act = doDraft(body.do)
  const trigger = when ? [whenText(when, name), onlyIf && ifText(onlyIf, name)].filter(Boolean).join(' ') : ''
  const action = onlyIf && act ? doText(act, name) : body.do.length === 1 ? t('auto.oneStep') : t('auto.steps', { n: body.do.length })
  return trigger ? `${trigger}, ${action}` : action
}
