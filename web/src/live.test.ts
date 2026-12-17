import { describe, expect, it } from 'vitest'
import type { Device, Entity } from './api/client'
import { applyMessage, emptyState } from './live'

const device: Device = { id: 'd', plugin: 'p', entry: 'e', key: 'k', name: 'Node', room: null, available: true, enabled: true, always_on: false }
const entity = (state: unknown): Entity => ({ id: 'd.t', device: 'd', key: 't', kind: 'sensor', name: 'T', state, unit: '°C', available: true })
const changed = (revision: number, value: Entity | null) => ({
  type: 'event' as const,
  revision,
  event: { id: String(revision), type: 'state.changed', source: 'plugin:p', time: 0, depth: 0, data: { entity: 'd.t', old: null, new: value } },
})

describe('applyMessage', () => {
  it('replaces state on snapshot and applies newer changes only', () => {
    const s = emptyState()
    applyMessage(s, { type: 'snapshot', revision: 5, devices: [device], entities: [entity(20)] })
    expect(s.ready).toBe(true)
    applyMessage(s, changed(5, entity(1)))
    expect(s.entities.get('d.t')?.state).toBe(20)
    applyMessage(s, changed(6, entity(21)))
    applyMessage(s, changed(6, entity(22)))
    expect(s.entities.get('d.t')?.state).toBe(22)
    applyMessage(s, changed(7, null))
    expect(s.entities.has('d.t')).toBe(false)
  })

  it('applies device changes and waits for a snapshot after a gap', () => {
    const s = emptyState()
    applyMessage(s, { type: 'snapshot', revision: 1, devices: [], entities: [] })
    applyMessage(s, {
      type: 'event',
      revision: 2,
      event: { id: 'x', type: 'device.changed', source: 'plugin:p', time: 0, depth: 0, data: { device: 'd', old: null, new: { ...device, room: 'Kitchen' } } },
    })
    expect(s.devices.get('d')?.room).toBe('Kitchen')
    applyMessage(s, { type: 'gap' })
    expect(s.ready).toBe(false)
    applyMessage(s, { type: 'snapshot', revision: 9, devices: [], entities: [] })
    expect(s.ready && s.devices.size === 0 && s.floor === 9).toBe(true)
  })

  it('keeps the latest other event for views that follow events', () => {
    const s = emptyState()
    applyMessage(s, { type: 'snapshot', revision: 1, devices: [], entities: [] })
    const event = { id: 'm', type: 'tapo.motion_detected', source: 'plugin:tapo', time: 1, depth: 0, data: { entity: 'd.camera' } }
    applyMessage(s, { type: 'event', revision: 2, event })
    expect(s.event).toEqual(event)
  })
})
