import { describe, expect, it } from 'vitest'
import { dataFrom, fieldsFrom } from './schemaForm'

describe('schema forms', () => {
  const schema = {
    type: 'object',
    required: ['host'],
    properties: {
      host: { type: 'string', title: 'Node address' },
      encryption_key: { type: 'string' },
      port: { type: 'integer', default: 6053 },
      mode: { type: 'string', enum: ['a', 'b'] },
      secure: { type: 'boolean' },
      nested: { type: 'object' },
    },
  }

  it('renders supported fields with secret detection', () => {
    const fields = fieldsFrom(schema)
    expect(fields.map((f) => [f.key, f.type, f.required])).toEqual([
      ['host', 'text', true],
      ['encryption_key', 'password', false],
      ['port', 'integer', false],
      ['mode', 'select', false],
      ['secure', 'boolean', false],
    ])
    expect(fields[0].label).toBe('Node address')
    expect(fields[1].label).toBe('Encryption key')
  })

  it('keeps the schema order with optional fields between required ones', () => {
    const fields = fieldsFrom({
      required: ['host', 'encryption_key'],
      properties: { host: { type: 'string' }, port: { type: 'integer' }, encryption_key: { type: 'string' } },
    })
    expect(fields.map((f) => f.key)).toEqual(['host', 'port', 'encryption_key'])
  })

  it('coerces values and drops empty optional ones', () => {
    const fields = fieldsFrom(schema)
    expect(dataFrom(fields, { host: 'node.local', encryption_key: '', port: 6053, mode: 'b', secure: true })).toEqual({
      host: 'node.local',
      port: 6053,
      mode: 'b',
      secure: true,
    })
  })
})
