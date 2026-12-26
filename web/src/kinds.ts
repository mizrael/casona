import type { Entity, Kind, WidgetType } from './api/client'
import { t, type Key } from './i18n'
import type { IconName } from './icons'

export type Mode = 'off' | 'heat' | 'cool' | 'auto'
export const MODES: readonly Mode[] = ['off', 'heat', 'cool', 'auto']
export const MODE_ICONS: Record<Mode, IconName> = { off: 'power', heat: 'flame', cool: 'snow', auto: 'auto' }
export const MODE_LABELS: Record<Mode, Key> = { off: 'modes.off', heat: 'modes.heat', cool: 'modes.cool', auto: 'modes.auto' }

export interface Thermostat {
  current: number | null
  heat_setpoint?: number | null
  cool_setpoint?: number | null
  mode: Mode
  unit: string
}

export interface MediaPlayer {
  status: 'playing' | 'idle'
  volume: number
  source?: string
  title?: string
}

export interface DimmerState {
  on: boolean
  brightness: number
}

export type Setpoint = 'heat' | 'cool'

export function setpointsFor(mode: Mode): Setpoint[] {
  if (mode === 'heat') return ['heat']
  if (mode === 'cool') return ['cool']
  if (mode === 'auto') return ['heat', 'cool']
  return []
}

export function supportedModes(e: Entity | undefined): Mode[] {
  const listed = e?.modes
  return listed?.length ? MODES.filter((m) => listed.includes(m)) : [...MODES]
}

export function shownSetpoints(mode: Mode, modes: Mode[]): Setpoint[] {
  const can = (s: Setpoint) => modes.includes(s) || modes.includes('auto')
  return setpointsFor(mode).filter(can)
}

export function isTemperature(e: Entity): boolean {
  return e.kind === 'sensor' && (e.unit === '°C' || e.unit === '°F')
}

export function entityIcon(e: Entity): IconName {
  switch (e.kind) {
    case 'sensor':
      if (e.key === 'battery') return 'battery'
      if (/floor/.test(e.key)) return 'floor'
      if (isTemperature(e)) return 'thermo'
      if (e.unit === '%') return 'drop'
      return 'chart'
    case 'binary':
      return e.key === 'battery_low' ? 'battery' : 'circle'
    case 'switch':
    case 'dimmer':
      return 'bulb'
    case 'thermostat':
      return 'flame'
    case 'camera':
      return 'video'
    case 'button':
      return 'hand'
    case 'media_player':
      return 'music'
  }
}

export function isOn(e: Entity): boolean {
  if (e.kind === 'dimmer') return (e.state as DimmerState | null)?.on === true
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
      return e.state === null ? '–' : e.state ? t('common.on') : t('common.off')
    case 'dimmer': {
      const light = e.state as DimmerState | null
      return light ? (light.on ? `${light.brightness}%` : t('common.off')) : '–'
    }
    case 'thermostat': {
      const t = e.state as Thermostat | null
      return t ? `${number(t.current)}°` : '–'
    }
    case 'media_player': {
      const player = e.state as MediaPlayer | null
      if (!player) return '–'
      return player.status === 'playing' ? (player.source ?? t('radio.playing')) : t('radio.idle')
    }
    default:
      return ''
  }
}

export const PRIMARY: Kind[] = ['camera', 'thermostat', 'dimmer', 'switch', 'button', 'media_player']

const ORDER: Kind[] = ['camera', 'thermostat', 'dimmer', 'switch', 'media_player', 'sensor', 'binary', 'button']

function rank(e: Entity): number {
  return ORDER.indexOf(e.kind)
}

export function compareEntities(a: Entity, b: Entity): number {
  return rank(a) - rank(b) || a.name.localeCompare(b.name)
}

export function deviceEntities(device: string, entities: Iterable<Entity>): Entity[] {
  return [...entities].filter((e) => e.device === device).sort(compareEntities)
}

export function tileIcon(e: Entity): IconName {
  return e.kind === 'thermostat' ? 'thermo' : e.kind === 'button' ? 'bell' : entityIcon(e)
}

export function current(e: Entity): unknown {
  return e.kind === 'thermostat' ? (e.state as Thermostat | null)?.current : e.state
}

export function setpoint(e: Entity): number | null {
  const t = e.state as Thermostat | null
  if (!t) return null
  const v = t.mode === 'cool' ? t.cool_setpoint : t.mode === 'off' ? null : t.heat_setpoint
  return typeof v === 'number' ? v : null
}

export const WIDGET_KINDS: Record<Exclude<WidgetType, 'group'>, { kinds: Kind[]; max: number }> = {
  value: { kinds: ['sensor', 'thermostat', 'binary'], max: 1 },
  control: { kinds: ['switch', 'dimmer', 'thermostat', 'button'], max: 1 },
  chart: { kinds: ['sensor', 'thermostat'], max: 3 },
  camera: { kinds: ['camera'], max: 1 },
}
