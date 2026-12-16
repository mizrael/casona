import type { Device, Room, RoomIcon } from './api/client'
import type { Key } from './i18n'
import type { IconName } from './icons'

export const ROOM_ICONS: Record<RoomIcon, IconName> = {
  living: 'sofa',
  kitchen: 'pot',
  dining: 'utensils',
  bedroom: 'bed',
  bathroom: 'bath',
  entrance: 'door',
  office: 'monitor',
  basement: 'stairs',
  garage: 'garage',
  garden: 'leaf',
  front_yard: 'mailbox',
  back_yard: 'picnic',
  laundry: 'washer',
  kids: 'star',
  attic: 'attic',
  storage: 'box',
  balcony: 'balcony',
  workshop: 'hammer',
  gym: 'dumbbell',
  other: 'dots',
}

export const ROOM_ICON_LABELS: Record<RoomIcon, Key> = {
  living: 'rooms.living',
  kitchen: 'rooms.kitchen',
  dining: 'rooms.dining',
  bedroom: 'rooms.bedroom',
  bathroom: 'rooms.bathroom',
  entrance: 'rooms.entrance',
  office: 'rooms.office',
  basement: 'rooms.basement',
  garage: 'rooms.garage',
  garden: 'rooms.garden',
  front_yard: 'rooms.frontYard',
  back_yard: 'rooms.backYard',
  laundry: 'rooms.laundry',
  kids: 'rooms.kids',
  attic: 'rooms.attic',
  storage: 'rooms.storage',
  balcony: 'rooms.balcony',
  workshop: 'rooms.workshop',
  gym: 'rooms.gym',
  other: 'common.other',
}

export const ICON_ORDER = Object.keys(ROOM_ICONS) as RoomIcon[]

export function roomIcon(room: Room | null | undefined): IconName {
  return room ? ROOM_ICONS[room.icon] : 'dots'
}

export function roomOf(rooms: Room[], device: Device | undefined): Room | undefined {
  return device?.room == null ? undefined : rooms.find((r) => r.id === device.room)
}

export function byName<T extends { name: string }>(list: T[]): T[] {
  return list.slice().sort((a, b) => a.name.localeCompare(b.name))
}

export function devicesByRoom(rooms: Room[], devices: Iterable<Device>): { room: Room | null; devices: Device[] }[] {
  const groups = new Map<number | null, Device[]>()
  for (const r of rooms) groups.set(r.id, [])
  const loose: Device[] = []
  for (const d of devices) {
    const list = d.room == null ? undefined : groups.get(d.room)
    if (list) list.push(d)
    else loose.push(d)
  }
  const out: { room: Room | null; devices: Device[] }[] = rooms.map((r) => ({ room: r, devices: byName(groups.get(r.id) ?? []) }))
  if (loose.length) out.push({ room: null, devices: byName(loose) })
  return out
}
