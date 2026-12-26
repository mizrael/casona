import { describe, expect, it } from 'vitest'
import { fromBody, idFromName, sentence, toBody, type Draft } from './automation'

describe('automation drafts', () => {
  const drafts: Draft[] = [
    {
      name: 'Heating off',
      enabled: true,
      when: { kind: 'threshold', entity: 'a.thermostat', field: 'current', dir: 'above', value: 21 },
      onlyIf: { kind: 'between', after: '22:00', before: '06:00' },
      act: { kind: 'mode', entity: 'a.thermostat', mode: 'off' },
    },
    {
      name: 'Doorbell light',
      enabled: false,
      when: { kind: 'event', type: 'esphome.event' },
      onlyIf: { kind: 'onoff', entity: 'b.dark', on: true },
      act: { kind: 'switch', entity: 'b.light', on: true },
    },
    {
      name: 'Morning',
      enabled: true,
      when: { kind: 'time', at: '07:00' },
      onlyIf: { kind: 'always' },
      act: { kind: 'press', entity: 'c.button' },
    },
  ]

  it('round-trips through the API body', () => {
    for (const d of drafts) {
      const body = JSON.parse(JSON.stringify(toBody(d)))
      expect(fromBody(idFromName(d.name), body)).toEqual(d)
    }
  })

  it('builds the M3 automation shape', () => {
    expect(toBody(drafts[0])).toEqual({
      when: { state: 'a.thermostat', field: 'current', above: 21 },
      if: { time: { after: '22:00', before: '06:00' } },
      do: [{ command: 'a.thermostat', name: 'set_mode', data: { mode: 'off' } }],
      enabled: true,
    })
  })

  it('refuses bodies the wizard cannot show', () => {
    const body = toBody(drafts[2])
    expect(fromBody('x', { ...body, do: [...body.do, { wait: 5 }] })).toBeNull()
    expect(fromBody('x', { ...body, if: { not: { state: 'a', to: true } } })).toBeNull()
    expect(fromBody('x', { ...body, when: { state: 'a', above: 1, below: 2 } })).toBeNull()
  })

  it('makes ids from names', () => {
    expect(idFromName(' Heating off > 21° ')).toBe('heating_off_21')
    expect(idFromName('Caffè')).toBe('caffe')
  })
})

describe('automation sentences', () => {
  const name = (id: string) => ({ 'a.lamp': 'Floor lamp', 'b.heat': 'Bedroom heater' })[id] ?? id

  it('reads a wizard automation as one sentence', () => {
    expect(sentence({ enabled: true, when: { time: '19:30' }, do: [{ command: 'a.lamp', name: 'turn_on' }] }, name)).toBe('At 19:30, turn on Floor lamp')
    expect(
      sentence(
        {
          enabled: true,
          when: { state: 'b.heat', field: 'current', below: 17 },
          if: { time: { after: '22:00', before: '06:00' } },
          do: [{ command: 'b.heat', name: 'set_mode', data: { mode: 'heat' } }],
        },
        name,
      ),
    ).toBe('When Bedroom heater drops below 17 between 22:00 and 06:00, set Bedroom heater to Heat')
  })

  it('counts the steps it cannot describe', () => {
    expect(sentence({ enabled: true, when: { time: '23:30' }, do: [{ command: 'a.lamp', name: 'turn_off' }, { wait: 5 }] }, name)).toBe('At 23:30, 2 steps')
    expect(sentence({ enabled: true, when: { state: 'b.heat', to: 'x' }, do: [{ wait: 5 }] }, name)).toBe('1 step')
  })
})
