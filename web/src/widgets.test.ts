import { describe, expect, it } from 'vitest'
import type { Device, Entity, Room } from './api/client'
import { deviceDraft, deviceIcon, devicePatch, displayType, onBattery } from './devices'
import { deviceRows, deviceTree } from './deviceTree'
import { deviceEntities } from './kinds'
import { applyMessage, emptyState } from './live'
import { LOOSE, candidates, defaultHome, deviceSummary, homeLayout, moved, resolve, widgetCamera } from './widgets'

const room = (id: number, name: string): Room => ({ id, name, icon: 'other', position: id })
const device = (id: string, room: number | null): Device => ({ id, plugin: 'p', entry: 'e', key: id, name: id.toUpperCase(), room, available: true, enabled: true, always_on: false })
const entity = (device: string, key: string, kind: Entity['kind'], state: unknown, unit: string | null = null): Entity => ({
  id: `${device}.${key}`,
  device,
  key,
  kind,
  name: key,
  state,
  unit,
  available: true,
})

const rooms = [room(1, 'Kitchen'), room(2, 'Attic')]
const devices = new Map([device('a', 1), device('b', null), device('c', 9)].map((d) => [d.id, d]))
const entities = new Map(
  [
    entity('a', 't', 'sensor', 20.5, '°C'),
    entity('a', 'h', 'sensor', 48, '%'),
    entity('b', 'heat', 'thermostat', { current: 21.5, heat_setpoint: 22, mode: 'heat', unit: '°C' }),
    entity('b', 'win', 'binary', false),
    entity('c', 'cam', 'camera', null),
  ].map((e) => [e.id, e]),
)
const world = { devices, entities, rooms }

describe('device labels', () => {
  it('sends only actual edits, without pinning the integration name', () => {
    const original: Device = { ...device('a', 1), name: ` ${'a'.repeat(70)} ` }
    const draft = deviceDraft(original)
    draft.name = draft.name.trim()
    draft.room = 2
    expect(devicePatch(original, draft)).toEqual({ room: 2 })
    draft.name = ' Night light '
    draft.display_type = 'lamp'
    draft.icon = 'moon'
    expect(devicePatch(original, draft)).toEqual({ name: 'Night light', room: 2, display_type: 'lamp', icon: 'moon' })
  })

  it('clears overrides independently and falls back to the first entity without changing its control', () => {
    const original: Device = { ...device('d', 1), display_type: 'plug', icon: 'moon' }
    const draft = deviceDraft(original)
    const dimmer = entity('d', 'light', 'dimmer', { on: true, brightness: 35 })
    expect(deviceIcon(draft, dimmer)).toBe('moon')
    draft.icon = null
    expect(devicePatch(original, draft)).toEqual({ icon: null })
    expect(deviceIcon(draft, dimmer)).toBe('plug')
    expect(candidates('control', [dimmer])).toEqual([dimmer])
    draft.display_type = null
    draft.room = null
    expect(devicePatch(original, draft)).toEqual({ display_type: null, room: null, icon: null })
    expect(deviceIcon(draft, dimmer)).toBe('bulb')
    expect(displayType(draft, dimmer)).toBe('Dimmer')
    expect(deviceIcon(draft)).toBe('cpu')
  })
})

describe('camera live view', () => {
  it('sends always_on only when it changes', () => {
    const original = device('c', 1)
    const draft = deviceDraft(original)
    expect(devicePatch(original, draft)).toEqual({})
    draft.always_on = true
    expect(devicePatch(original, draft)).toEqual({ always_on: true })
  })

  it('sends enabled only when Use this device changes', () => {
    const original = device('c', 1)
    const draft = deviceDraft(original)
    draft.enabled = !original.enabled
    expect(devicePatch(original, draft)).toEqual({ enabled: !original.enabled })
  })

  it('plays always-on cameras by themselves and on-demand ones on tap', () => {
    const cam = entity('c', 'cam', 'camera', null)
    const list = [entity('c', 'privacy', 'switch', false), cam]
    const c = device('c', 1)
    expect(widgetCamera(c, list)).toEqual({ entity: cam.id, manual: true })
    expect(widgetCamera({ ...c, always_on: true }, list)).toEqual({ entity: cam.id, manual: false })
    expect(widgetCamera({ ...c, always_on: true, enabled: false }, list)).toBeUndefined()
    expect(widgetCamera({ ...c, always_on: true, plugin: 'tapo', model: 'D230' }, list)).toEqual({ entity: cam.id, manual: true })
    expect(widgetCamera({ ...c, always_on: true }, [...list, entity('c', 'battery', 'sensor', 80, '%')])).toEqual({ entity: cam.id, manual: true })
    expect(widgetCamera(device('a', 1), list)).toBeUndefined()
    expect(widgetCamera(undefined, list)).toBeUndefined()
  })

  it('knows a camera runs on battery only from a battery reading or a Tapo battery model', () => {
    const cam = entity('c', 'cam', 'camera', null)
    expect(onBattery({ plugin: 'tapo', model: 'C100' }, [cam])).toBe(false)
    expect(onBattery({ plugin: 'onvif', model: 'C410' }, [cam])).toBe(false)
    expect(onBattery({ plugin: 'tapo', model: 'Tapo C410(EU)' }, [cam])).toBe(true)
    expect(onBattery({ plugin: 'tapo', model: 'D230S1' }, [cam])).toBe(true)
    expect(onBattery({ plugin: 'other' }, [cam, entity('c', 'battery', 'sensor', 80, '%')])).toBe(true)
  })
})

describe('device tree', () => {
  const hub = { ...device('hub', 1), plugin: 'tapo', model: 'H200(EU)' }
  const bell = { ...device('bell', 2), plugin: 'tapo', parent: hub.id, model: 'D230' }
  const lamp = { ...device('lamp', null), plugin: 'tapo', display_type: 'lamp', icon: 'moon' } as const
  const rows = deviceRows([bell, lamp, hub], [
    entity('hub', 'siren', 'switch', false),
    entity('bell', 'battery', 'sensor', 75, '%'),
    entity('lamp', 'power', 'switch', false),
  ], rooms)

  it('keeps unrelated devices in one connection separate and counts only matching children', () => {
    expect(deviceTree(rows).branches.map((b) => b.root.device.id)).toEqual(['hub', 'lamp'])
    const result = deviceTree(rows, 'device.doorbell', '2')
    expect(result.count).toBe(1)
    expect(result.branches).toMatchObject([{ context: true, root: { icon: 'router' }, children: [{ icon: 'bell' }] }])
    expect(deviceTree(rows, 'device.doorbell', '1').branches).toEqual([])
    expect(deviceTree(rows, 'device.hub').branches[0].children).toEqual([])
    expect(deviceTree(rows, 'device.lamp', 'none').branches[0].root.icon).toBe('moon')
  })

  it('shows missing or foreign parents as separate roots during live refreshes', () => {
    const orphan = deviceRows([bell, { ...hub, entry: 'another' }], [], [])
    expect(deviceTree(orphan).branches).toHaveLength(2)
    expect(deviceTree(orphan.slice(0, 1)).branches[0].root.device.id).toBe('bell')
  })
})

describe('widgets', () => {
  it('offers dimmer controls and shows a level only when the light is on', () => {
    const light = entity('d', 'light', 'dimmer', { on: true, brightness: 65 })
    expect(candidates('control', [light])).toEqual([light])
    expect(deviceSummary('d', [light]).small).toBe('65%')
    light.state = { on: false, brightness: 65 }
    expect(deviceSummary('d', [light]).small).toBe('Off')
  })

  it('builds the default Home from rooms with devices, then a No room group', () => {
    const home = defaultHome(rooms, devices.values())
    expect(home.map((w) => [w.room ?? null, w.id])).toEqual([[1, -1], [null, LOOSE]])
    expect(resolve(home[1], world)?.devices.map((d) => d.id)).toEqual(['b', 'c'])
  })

  it('marks widgets whose sources are gone as unavailable', () => {
    expect(resolve({ id: 1, type: 'value', entities: ['a.t'] }, world)?.entities[0].id).toBe('a.t')
    expect(resolve({ id: 1, type: 'chart', entities: ['a.t', 'gone.x'] }, world)).toBeNull()
    expect(resolve({ id: 1, type: 'group', room: 7 }, world)).toBeNull()
    expect(resolve({ id: 1, type: 'group', device: 'zz' }, world)).toBeNull()
  })

  it('offers only entities that fit the widget type', () => {
    const ids = (t: Parameters<typeof candidates>[0]) => candidates(t, entities.values()).map((e) => e.id)
    expect(ids('value')).toEqual(['a.t', 'a.h', 'b.heat', 'b.win'])
    expect(ids('control')).toEqual(['b.heat'])
    expect(ids('chart')).toEqual(['a.t', 'a.h', 'b.heat'])
    expect(ids('camera')).toEqual(['c.cam'])
    expect(ids('group')).toEqual([])
  })

  it('puts the device control first and summarizes rows', () => {
    expect(deviceEntities('b', entities.values()).map((e) => e.key)).toEqual(['heat', 'win'])
    expect(deviceSummary('b', entities.values())).toMatchObject({ main: '21.5°', small: 'to 22°' })
    expect(deviceSummary('a', entities.values())).toMatchObject({ main: '20.5°', small: '48%' })
  })

  it('records the layout revision from the socket', () => {
    const s = emptyState()
    applyMessage(s, { type: 'layout', revision: 3 })
    expect(s.layoutRevision).toBe(3)
  })
})

describe('reordering', () => {
  it('moves one tile to the drop position and keeps the rest in order', () => {
    expect(moved(['a', 'b', 'c', 'd'], 0, 2)).toEqual(['b', 'c', 'a', 'd'])
    expect(moved(['a', 'b', 'c', 'd'], 3, 1)).toEqual(['a', 'd', 'b', 'c'])
    expect(moved(['a', 'b'], 1, 0)).toEqual(['b', 'a'])
  })
})

describe('home layout', () => {
  it('makes the first thermostat the hero and groups the rest by room', () => {
    const layout = homeLayout(defaultHome(rooms, devices.values()), world)
    expect(layout.hero?.entity.id).toBe('b.heat')
    expect(layout.sections.map((s) => [s.title, s.rows.map((r) => r.device.id)])).toEqual([
      ['Kitchen', ['a']],
      ['No room', ['c']],
    ])
  })

  it('puts entity widgets in their room and keeps charts and metrics as cards', () => {
    const layout = homeLayout(
      [
        { id: 1, type: 'value', entities: ['a.h'] },
        { id: 2, type: 'group', room: 1 },
        { id: 3, type: 'chart', entities: ['a.t'] },
        { id: 4, type: 'value', metric: { plugin: 'linux', key: 'cpu_cores' } },
        { id: 5, type: 'control', entities: ['b.heat'] },
      ],
      world,
    )
    expect(layout.hero?.device.id).toBe('b')
    expect(layout.sections).toHaveLength(1)
    expect(layout.sections[0].rows.map((r) => [r.device.id, r.entity?.id, r.title])).toEqual([['a', 'a.h', 'h']])
    expect(layout.cards.map((w) => w.id)).toEqual([3, 4])
  })

  it('never promotes a value widget and keeps cameras from room groups', () => {
    const value = homeLayout([{ id: 1, type: 'value', entities: ['b.heat'] }], world)
    expect(value.hero).toBeUndefined()
    expect(value.sections[0].rows.map((r) => r.entity?.id)).toEqual(['b.heat'])
    const loose = homeLayout([{ id: LOOSE, type: 'group' }], { ...world, rooms: [] })
    expect(loose.sections[0].cameras.map((c) => c.entity)).toEqual(['c.cam'])
  })
})
