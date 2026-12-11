import type { Entity } from './api/client'
import type { IconName } from './icons'

export type Mode = 'off' | 'heat' | 'cool' | 'auto'
export const MODES: readonly Mode[] = ['off', 'heat', 'cool', 'auto']
export const MODE_ICONS: Record<Mode, IconName> = { off: 'power', heat: 'flame', cool: 'snow', auto: 'auto' }
export const MODE_LABELS: Record<Mode, string> = { off: 'Off', heat: 'Heat', cool: 'Cool', auto: 'Auto' }

export interface Thermostat {
  current: number | null
  heat_setpoint?: number | null
  cool_setpoint?: number | null
  mode: Mode
  unit: string
}

export type Setpoint = 'heat' | 'cool'

export function setpointsFor(mode: Mode): Setpoint[] {
  if (mode === 'heat') return ['heat']
  if (mode === 'cool') return ['cool']
  if (mode === 'auto') return ['heat', 'cool']
  return []
}

export function isTemperature(e: Entity): boolean {
  return e.kind === 'sensor' && (e.unit === '°C' || e.unit === '°F')
}

export function entityIcon(e: Entity): IconName {
  switch (e.kind) {
    case 'sensor':
      if (isTemperature(e)) return 'thermo'
      if (e.unit === '%') return 'drop'
      return 'chart'
    case 'binary':
      return 'circle'
    case 'switch':
      return 'bulb'
    case 'thermostat':
      return 'flame'
    case 'camera':
      return 'video'
    case 'button':
      return 'hand'
  }
}

export function isOn(e: Entity): boolean {
  return (e.kind === 'switch' || e.kind === 'binary') && e.state === true
}

export function number(value: unknown): string {
  if (typeof value !== 'number' || !Number.isFinite(value)) return '–'
  return Number.isInteger(value) ? String(value) : value.toFixed(1)
}

export function shortUnit(unit: string | null | undefined): string {
  return unit === '°C' || unit === '°F' ? '°' : (unit ?? '')
}

export function formatState(e: Entity): string {
  if (!e.available) return '–'
  switch (e.kind) {
    case 'sensor':
      return e.state === null ? '–' : `${number(e.state)}${shortUnit(e.unit)}`
    case 'binary':
    case 'switch':
      return e.state === null ? '–' : e.state ? 'On' : 'Off'
    case 'thermostat': {
      const t = e.state as Thermostat | null
      return t ? `${number(t.current)}°` : '–'
    }
    default:
      return ''
  }
}
