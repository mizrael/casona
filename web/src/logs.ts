import { onBeforeUnmount, ref, watch } from 'vue'
import { api, type LogEntry, type LogLevel, type Reason } from './api/client'
import type { IconName } from './icons'
import { pluginTitle } from './integrations'
import { live } from './live'
import { latest, throttled } from './throttle'

export interface LogQuery {
  plugin?: string
  entry?: string
  level?: LogLevel
  limit?: number
}

export const REFRESH_MS = 1000

export function useLogs(query: () => LogQuery) {
  const logs = ref<LogEntry[]>([])
  const loaded = ref(false)
  const load = latest(
    async () => (await api.GET('/logs', { params: { query: query() } })).data ?? [],
    (data) => {
      logs.value = data
      loaded.value = true
    },
  )
  const refresh = throttled(load, REFRESH_MS)

  watch(query, load, { immediate: true, deep: true })
  watch(() => live.logsRevision, refresh.schedule)
  onBeforeUnmount(refresh.cancel)
  return { logs, loaded }
}

export const REASON_LABEL: Record<Reason, string> = {
  normal_stop: 'Normal stop',
  crash: 'Crash',
  connection_lost: 'Connection lost',
  wrong_credentials: 'Wrong credentials',
  rate_limited: 'Rate limited',
  unsupported: 'Not supported',
  timeout: 'Timeout',
  other: 'Other',
}

export interface Field {
  icon: IconName
  label: string
  value: string
  code?: boolean
}

type Details = Record<string, unknown>

function scalar(value: unknown): string | undefined {
  return typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean' ? String(value) : undefined
}

export function uptime(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  if (h > 0) return m > 0 ? `${h} h ${m} min` : `${h} h`
  if (m > 0) return `${m} min`
  return `${s} s`
}

function command(details: Details): string | undefined {
  const name = scalar(details.command)
  if (name === undefined) return undefined
  const args = details.args
  const values =
    args !== null && typeof args === 'object' && !Array.isArray(args)
      ? Object.values(args).map(scalar).filter((v): v is string => v !== undefined)
      : []
  return [name, ...values].join(' · ')
}

export function fields(entry: LogEntry): Field[] {
  const details = (entry.details ?? {}) as Details
  const out: Field[] = [
    {
      icon: 'plug',
      label: 'Integration',
      value: entry.version ? `${pluginTitle(entry.plugin)} · v${entry.version}` : pluginTitle(entry.plugin),
    },
  ]
  if (entry.entry_name) out.push({ icon: 'user', label: 'Account', value: entry.entry_name })
  if (entry.device_name) out.push({ icon: 'cpu', label: 'Device', value: entry.device_name })
  const cmd = command(details)
  if (cmd) out.push({ icon: 'zap', label: 'Command', value: cmd, code: true })
  if (entry.reason) out.push({ icon: 'shield', label: 'Reason', value: REASON_LABEL[entry.reason] })
  if (entry.code) out.push({ icon: 'key', label: 'Code', value: entry.code, code: true })
  if (typeof details.uptime_s === 'number') out.push({ icon: 'clock', label: 'Uptime', value: uptime(details.uptime_s) })
  return out
}

export function raw(entry: LogEntry): string {
  const shown = Object.entries(entry).filter(([k, v]) => k !== 'id' && k !== 'time' && k !== 'related' && v != null)
  return JSON.stringify({ time: new Date(entry.time).toISOString(), ...Object.fromEntries(shown) }, null, 2)
}

export function bytes(text: string): number {
  return new TextEncoder().encode(text).length
}

export function detailTime(ms: number, now = new Date()): string {
  const at = new Date(ms)
  const time = at.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })
  if (at.toDateString() === now.toDateString()) return `Today ${time}`
  return `${at.toLocaleDateString([], { day: 'numeric', month: 'short' })} ${time}`
}
