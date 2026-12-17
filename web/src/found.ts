import type { IconName } from './icons'

export const FOUND_SHOWN = 3

export function foundIcon(plugin: string): IconName {
  return plugin === 'tapo' ? 'video' : 'cpu'
}

export function foundForm(schema: Record<string, unknown>, prefill: Record<string, string>): Record<string, unknown> {
  const required = Array.isArray(schema.required) ? (schema.required as string[]) : []
  const properties = Object.fromEntries(
    Object.entries((schema.properties as Record<string, Record<string, unknown>> | undefined) ?? {}).filter(
      ([key, field]) => !(key in prefill) && (required.includes(key) || !('default' in field)),
    ),
  )
  return { ...schema, properties, required: required.filter((key) => !(key in prefill)) }
}

export function withoutField(schema: Record<string, unknown>, key: string): Record<string, unknown> {
  const properties = { ...((schema.properties as Record<string, unknown> | undefined) ?? {}) }
  delete properties[key]
  const required = Array.isArray(schema.required) ? (schema.required as string[]).filter((k) => k !== key) : schema.required
  return { ...schema, properties, ...(required === undefined ? {} : { required }) }
}
