import type { Device, Entity, Room, Widget, WidgetType } from './api/client'
import { onBattery } from './devices'
import { WIDGET_KINDS, current, deviceEntities, formatState, isTemperature, number, setpoint } from './kinds'
import { t, type Key } from './i18n'
import type { IconName } from './icons'
import { roomIcon } from './rooms'

export const MAX_WIDGETS = 24
export const LOOSE = 0

export const WIDGET_TYPES: { type: WidgetType; icon: IconName; label: Key }[] = [
  { type: 'value', icon: 'gauge', label: 'widgets.value' },
  { type: 'control', icon: 'power', label: 'widgets.control' },
  { type: 'chart', icon: 'chart', label: 'widgets.chart' },
  { type: 'camera', icon: 'video', label: 'widgets.camera' },
  { type: 'group', icon: 'devices', label: 'widgets.group' },
]

export interface World {
  devices: Map<string, Device>
  entities: Map<string, Entity>
  rooms: Room[]
}

export interface Resolved {
  entities: Entity[]
  device?: Device
  room?: Room
  devices: Device[]
}

export function resolve(w: Widget, world: World): Resolved | null {
  if (w.type === 'group') {
    if (w.id === LOOSE) {
      const devices = [...world.devices.values()]
        .filter((d) => d.room == null || !world.rooms.some((r) => r.id === d.room))
        .sort((a, b) => a.name.localeCompare(b.name))
      return { entities: [], devices }
    }
    if (w.room != null) {
      const room = world.rooms.find((r) => r.id === w.room)
      if (!room) return null
      const devices = [...world.devices.values()].filter((d) => d.room === room.id).sort((a, b) => a.name.localeCompare(b.name))
      return { entities: [], room, devices }
    }
    const device = w.device ? world.devices.get(w.device) : undefined
    if (!device) return null
    return { entities: deviceEntities(device.id, world.entities.values()), device, devices: [device] }
  }
  const entities = (w.entities ?? []).map((id) => world.entities.get(id))
  if (entities.length === 0 || entities.some((e) => !e)) return null
  const list = entities as Entity[]
  return { entities: list, device: world.devices.get(list[0].device), devices: [] }
}

export function widgetTitle(w: Widget, r: Resolved | null): string {
  if (w.title) return w.title
  if (!r) return ''
  if (w.type === 'group') return r.room?.name ?? r.device?.name ?? ''
  if (w.type === 'value') return r.entities[0].name
  return r.device?.name ?? r.entities[0].name
}

export function widgetIcon(w: Widget, r: Resolved | null): IconName {
  if (w.type === 'group' && w.id === LOOSE) return 'dots'
  if (w.type === 'group' && r?.room) return roomIcon(r.room)
  return WIDGET_TYPES.find((t) => t.type === w.type)?.icon ?? 'layout'
}

export function candidates(type: WidgetType, entities: Iterable<Entity>): Entity[] {
  if (type === 'group') return []
  const kinds = WIDGET_KINDS[type].kinds
  return [...entities].filter((e) => kinds.includes(e.kind))
}

export interface Summary {
  main: string
  small: string
  pill?: { text: string; on: boolean }
}

export function deviceSummary(device: string, entities: Iterable<Entity>): Summary {
  const list = deviceEntities(device, entities).filter((e) => e.available)
  const thermostat = list.find((e) => e.kind === 'thermostat')
  if (thermostat) {
    const target = setpoint(thermostat)
    return { main: `${number(current(thermostat))}°`, small: target === null ? '' : `→ ${number(target)}°` }
  }
  const sw = list.find((e) => e.kind === 'switch' || e.kind === 'dimmer')
  if (sw) return { main: '', small: formatState(sw) }
  const binary = list.find((e) => e.kind === 'binary')
  if (binary) return { main: '', small: '', pill: { text: formatState(binary), on: binary.state === true } }
  const sensors = list
    .filter((e) => e.kind === 'sensor' && typeof e.state === 'number')
    .sort((a, b) => Number(isTemperature(b)) - Number(isTemperature(a)))
  return { main: sensors[0] ? formatState(sensors[0]) : '', small: sensors[1] ? formatState(sensors[1]) : '' }
}

export interface WidgetCamera {
  entity: string
  manual: boolean
}

export function widgetCamera(device: Device | undefined, entities: Iterable<Entity>): WidgetCamera | undefined {
  if (!device?.enabled) return undefined
  const list = [...entities].filter((e) => e.device === device.id)
  const camera = list.find((e) => e.kind === 'camera')
  if (!camera) return undefined
  if (device.always_on) return { entity: camera.id, manual: false }
  return onBattery(device, list) ? { entity: camera.id, manual: true } : undefined
}

export function moved<T>(list: T[], from: number, to: number): T[] {
  const out = list.slice()
  const [item] = out.splice(from, 1)
  out.splice(to, 0, item)
  return out
}

export function defaultHome(rooms: Room[], devices: Iterable<Device>): Widget[] {
  const used = new Set<number>()
  let loose = false
  for (const d of devices) {
    if (d.room != null && rooms.some((r) => r.id === d.room)) used.add(d.room)
    else loose = true
  }
  const out: Widget[] = rooms.filter((r) => used.has(r.id)).map((r) => ({ id: -r.id, type: 'group', room: r.id }))
  if (loose) out.push({ id: LOOSE, type: 'group', title: t('rooms.none') })
  return out
}
