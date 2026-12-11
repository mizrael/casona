import type { IconName } from './icons'

export interface Field {
  key: string
  label: string
  type: 'text' | 'password' | 'number' | 'integer' | 'boolean' | 'select'
  options: string[]
  required: boolean
  icon: IconName
  initial: string | boolean
}

interface PropSchema {
  type?: string | string[]
  title?: string
  format?: string
  enum?: unknown[]
  default?: unknown
  writeOnly?: boolean
}

const SECRET = /pass|secret|key|token/i

function label(key: string, schema: PropSchema): string {
  if (schema.title) return schema.title
  const words = key.replace(/[_-]+/g, ' ').trim()
  return words.charAt(0).toUpperCase() + words.slice(1)
}

function icon(key: string, type: Field['type']): IconName {
  if (type === 'password') return 'key'
  if (/host|address|url|ip/i.test(key)) return 'wifi'
  if (/mail|user|name|login|account/i.test(key)) return 'user'
  return 'edit'
}

function fieldType(key: string, s: PropSchema): Field['type'] | null {
  const t = Array.isArray(s.type) ? s.type.find((x) => x !== 'null') : s.type
  if (Array.isArray(s.enum) && s.enum.every((v) => typeof v === 'string')) return 'select'
  if (t === 'boolean') return 'boolean'
  if (t === 'integer') return 'integer'
  if (t === 'number') return 'number'
  if (t === 'string' || t === undefined) return s.format === 'password' || s.writeOnly || SECRET.test(key) ? 'password' : 'text'
  return null
}

export function fieldsFrom(schema: Record<string, unknown>): Field[] {
  const props = (schema.properties ?? {}) as Record<string, PropSchema>
  const required = new Set(Array.isArray(schema.required) ? (schema.required as string[]) : [])
  const fields: Field[] = []
  for (const [key, s] of Object.entries(props)) {
    const type = fieldType(key, s)
    if (!type) continue
    const initial = type === 'boolean' ? s.default === true : s.default === undefined || s.default === null ? '' : String(s.default)
    fields.push({ key, label: label(key, s), type, options: (s.enum as string[]) ?? [], required: required.has(key), icon: icon(key, type), initial })
  }
  return fields.sort((a, b) => Number(b.required) - Number(a.required))
}

export function dataFrom(fields: Field[], values: Record<string, string | number | boolean>): Record<string, unknown> {
  const data: Record<string, unknown> = {}
  for (const f of fields) {
    const v = values[f.key]
    if (f.type === 'boolean') {
      data[f.key] = v === true
      continue
    }
    if (v === '' || v === undefined || typeof v === 'boolean') continue
    if (f.type === 'number' || f.type === 'integer') {
      const n = Number(v)
      if (Number.isFinite(n) && (f.type === 'number' || Number.isInteger(n))) data[f.key] = n
      continue
    }
    data[f.key] = v
  }
  return data
}
