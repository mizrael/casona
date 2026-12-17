import { describe, expect, it } from 'vitest'
import type { Entity } from './api/client'
import { deviceEntities, entityIcon, shownSetpoints, supportedModes } from './kinds'
import { displayType } from './devices'

const thermostat = (modes?: string[]): Entity => ({
  id: 'd.t',
  device: 'd',
  key: 't',
  kind: 'thermostat',
  name: 'T',
  state: { current: 20, mode: 'heat', unit: '°C', heat_setpoint: 21 },
  unit: null,
  ...(modes ? { modes: modes as Entity['modes'] } : {}),
  available: true,
})

describe('thermostat modes', () => {
  it('offers only the modes the device lists, in the usual order', () => {
    expect(supportedModes(thermostat(['heat', 'off']))).toEqual(['off', 'heat'])
    expect(supportedModes({ ...thermostat(['off', 'heat']), state: null, available: false })).toEqual(['off', 'heat'])
    expect(supportedModes(thermostat())).toEqual(['off', 'heat', 'cool', 'auto'])
    expect(supportedModes(undefined)).toEqual(['off', 'heat', 'cool', 'auto'])
  })

  it('hides setpoints the device cannot use', () => {
    expect(shownSetpoints('heat', ['off', 'heat'])).toEqual(['heat'])
    expect(shownSetpoints('auto', ['off', 'heat'])).toEqual(['heat'])
    expect(shownSetpoints('auto', ['off', 'heat', 'cool', 'auto'])).toEqual(['heat', 'cool'])
  })
})

describe('device entities', () => {
  it('lists a camera before its privacy switch, so the device reads as a camera', () => {
    const e = (key: string, kind: Entity['kind']): Entity => ({ id: `c.${key}`, device: 'c', key, kind, name: key, state: null, unit: null, available: true })
    const list = deviceEntities('c', [e('privacy', 'switch'), e('camera', 'camera')])
    expect(list.map((x) => x.key)).toEqual(['camera', 'privacy'])
    expect(displayType({ plugin: 'tapo', model: 'C100' }, list[0])).toBe('Camera')
  })
})

describe('entity icons', () => {
  it('shows batteries as batteries, not humidity', () => {
    const e = (key: string, kind: Entity['kind'], unit: string | null): Entity => ({ id: `d.${key}`, device: 'd', key, kind, name: key, state: 50, unit, available: true })
    expect(entityIcon(e('battery', 'sensor', '%'))).toBe('battery')
    expect(entityIcon(e('battery_low', 'binary', null))).toBe('battery')
    expect(entityIcon(e('humidity', 'sensor', '%'))).toBe('drop')
  })
})
