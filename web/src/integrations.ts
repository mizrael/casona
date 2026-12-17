import type { Device, EntryInfo, Entity, LogLevel, PluginInfo } from './api/client'
import { locale, t, type Key } from './i18n'
import type { IconName } from './icons'

export type Health = 'ok' | 'bad' | 'idle' | 'off'

export const HEALTH_LABEL: Record<Health, Key> = { ok: 'common.online', bad: 'common.error', idle: 'common.offline', off: 'common.off' }

export const LEVEL_ICON: Record<LogLevel, IconName> = { info: 'info', warning: 'warn', error: 'err' }

export function pluginTitle(id: string): string {
  if (id === 'esphome') return 'ESPHome'
  if (id === 'mcp') return 'Neon Clock'
  return id.charAt(0).toUpperCase() + id.slice(1)
}

export function deviceHealth(device: Device): Health {
  if (!device.enabled) return 'off'
  return device.available ? 'ok' : 'bad'
}

export function entryHealth(entry: EntryInfo, online: boolean, devices: Device[]): Health {
  if (entry.status === 'off') return 'off'
  if (!online || entry.status === 'starting') return 'idle'
  if (entry.status === 'down') return 'bad'
  const on = devices.filter((d) => d.enabled)
  return on.length === 0 || on.some((d) => d.available) ? 'ok' : 'bad'
}

export function pluginHealth(plugin: PluginInfo, entries: Health[]): Health {
  if (!plugin.enabled) return 'off'
  if (!plugin.online) return 'idle'
  return entries.includes('bad') ? 'bad' : 'ok'
}

export function groupIcon(entities: Entity[]): IconName {
  if (entities.some((e) => e.kind === 'thermostat')) return 'flame'
  if (entities.some((e) => e.kind === 'camera')) return 'video'
  if (entities.some((e) => e.kind === 'media_player')) return 'music'
  return 'cpu'
}

export function logTime(ms: number, now = new Date()): string {
  const at = new Date(ms)
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
  const days = Math.round((day(now) - day(at)) / 86_400_000)
  if (days === 0) return at.toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit' })
  if (days === 1) return t('common.yesterday')
  return at.toLocaleDateString(locale.value, { day: 'numeric', month: 'short' })
}
