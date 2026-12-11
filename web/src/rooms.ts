import type { Device, Entity } from './api/client'
import type { IconName } from './icons'
import { isOn, isTemperature } from './kinds'

export interface Room {
  key: string
  name: string | null
  devices: Device[]
  entities: Entity[]
  temperature: Entity | null
  on: number
}

export function roomKey(room: string | null | undefined): string {
  return room ?? ''
}

export function groupRooms(devices: Iterable<Device>, entities: Iterable<Entity>): Room[] {
  const byDevice = new Map<string, Entity[]>()
  for (const e of entities) {
    const list = byDevice.get(e.device)
    if (list) list.push(e)
    else byDevice.set(e.device, [e])
  }
  const rooms = new Map<string, Room>()
  for (const d of devices) {
    const key = roomKey(d.room)
    let room = rooms.get(key)
    if (!room) {
      room = { key, name: d.room ?? null, devices: [], entities: [], temperature: null, on: 0 }
      rooms.set(key, room)
    }
    room.devices.push(d)
    room.entities.push(...(byDevice.get(d.id) ?? []))
  }
  for (const room of rooms.values()) {
    room.devices.sort((a, b) => a.name.localeCompare(b.name))
    room.entities.sort((a, b) => a.name.localeCompare(b.name))
    room.temperature = room.entities.find((e) => isTemperature(e) && e.available && typeof e.state === 'number') ?? null
    room.on = room.entities.filter((e) => e.kind === 'switch' && isOn(e)).length
  }
  return [...rooms.values()].sort((a, b) => {
    if (a.name === null) return 1
    if (b.name === null) return -1
    return a.name.localeCompare(b.name)
  })
}

const ROOM_ICONS: [RegExp, IconName][] = [
  [/living|lounge|sofa|salon|soggiorno/i, 'sofa'],
  [/bed|sleep|camera da letto/i, 'bed'],
  [/kitchen|cucina/i, 'pot'],
  [/bath|shower|wc|bagno/i, 'bath'],
  [/entr|hall|door|ingresso/i, 'door'],
  [/garden|yard|outdoor|giardino/i, 'tree'],
  [/office|study|studio/i, 'desk'],
]

export function roomIcon(name: string | null): IconName {
  if (name === null) return 'cpu'
  return ROOM_ICONS.find(([re]) => re.test(name))?.[1] ?? 'house'
}

export function roomColor(name: string | null): string {
  if (name === null) return 'c3'
  let h = 0
  for (const ch of name) h = (h * 31 + ch.charCodeAt(0)) >>> 0
  return `c${h % 6}`
}
