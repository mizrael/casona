import type { Device, Entity, Room } from './api/client'
import { deviceIcon, deviceType } from './devices'
import { compareEntities } from './kinds'
import { byName } from './rooms'

export function deviceRows(devices: Device[], entities: Iterable<Entity>, rooms: Room[]) {
  const first = new Map<string, Entity>()
  for (const e of entities) {
    const current = first.get(e.device)
    if (!current || compareEntities(e, current) < 0) first.set(e.device, e)
  }
  const roomById = new Map(rooms.map((r) => [r.id, r]))
  return byName(devices).map((device) => {
    const entity = first.get(device.id)
    const room = device.room == null ? undefined : roomById.get(device.room)
    const type = deviceType(device, entity) ?? 'common.other'
    return { device, room, type, icon: deviceIcon(device, entity) } as const
  })
}

type Row = ReturnType<typeof deviceRows>[number]

export function deviceTree(rows: Row[], type = '', room = '') {
  const roots = new Map(rows.filter((r) => !r.device.parent).map((r) => [r.device.id, r]))
  const children = new Map<Row, Row[]>()
  const top: Row[] = []
  const matches = (r: Row) => (!type || r.type === type) && (!room || String(r.room?.id ?? 'none') === room)
  for (const row of rows) {
    const d = row.device
    const parent = d.parent && roots.get(d.parent)
    if (!parent || parent.device.entry !== d.entry || parent.device.plugin !== d.plugin) {
      top.push(row)
    } else if (matches(row)) {
      const list = children.get(parent)
      if (list) list.push(row)
      else children.set(parent, [row])
    }
  }
  let count = 0
  const branches = top.flatMap((root) => {
    const nested = children.get(root) ?? []
    const context = !matches(root)
    count += nested.length + (context ? 0 : 1)
    return context && !nested.length ? [] : [{ root, context, children: nested }]
  })
  return { branches, count }
}
