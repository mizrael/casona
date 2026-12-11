import { describe, expect, it } from 'vitest'
import { foundForm } from './found'

describe('foundForm', () => {
  it('asks only for what the found item and defaults leave open', () => {
    const schema = {
      type: 'object',
      properties: {
        host: { type: 'string' },
        port: { type: 'integer', default: 6053 },
        name: { type: 'string' },
        encryption_key: { type: 'string' },
      },
      required: ['host', 'encryption_key'],
    }
    expect(foundForm(schema, { host: '10.0.0.5' })).toEqual({
      type: 'object',
      properties: { name: { type: 'string' }, encryption_key: { type: 'string' } },
      required: ['encryption_key'],
    })
    expect(Object.keys(schema.properties)).toHaveLength(4)
  })
})
