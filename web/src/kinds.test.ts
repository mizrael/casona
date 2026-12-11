import { describe, expect, it } from 'vitest'
import type { Entity } from './api/client'
import { shownSetpoints, supportedModes } from './kinds'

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
