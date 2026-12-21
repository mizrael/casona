import { readFileSync } from 'node:fs'

const MAX_VERSION = 32
const MAX_AUTHOR = 64
const MAX_HOMEPAGE = 256
const LICENSE = /^[A-Za-z0-9.+()\- ]{1,64}$/
const HIDDEN = /[\p{Cc}\u00ad\u061c\u180e\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff\u{e0000}-\u{e007f}]/u

export interface About {
  version: string
  author?: string
  license?: string
  homepage?: string
}

function visible(value: string, max: number, field: string): string {
  const text = value.trim()
  const length = [...text].length
  if (length < 1 || length > max || HIDDEN.test(text)) throw new Error(`${field} must be 1-${max} visible characters`)
  return text
}

function license(value: string): string {
  const text = value.trim()
  if (!LICENSE.test(text)) throw new Error('license must be an SPDX expression of at most 64 characters')
  return text
}

function homepage(value: string): string {
  let url: URL | null = null
  try {
    url = new URL(value)
  } catch {
    url = null
  }
  if (
    !url ||
    Buffer.byteLength(value) > MAX_HOMEPAGE ||
    url.protocol !== 'https:' ||
    !url.hostname ||
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    value.includes('?') ||
    value.includes('#')
  ) {
    throw new Error('homepage must be an https URL of at most 256 bytes, without user info, query or fragment')
  }
  return value
}

function authorName(author: unknown): string | undefined {
  if (typeof author === 'string') {
    const name = author.replace(/<[^>]*>|\([^)]*\)/g, '').trim()
    return name || undefined
  }
  if (author && typeof author === 'object' && 'name' in author && typeof author.name === 'string') return author.name
  return undefined
}

export function about(packageJson: URL): About {
  const pkg = JSON.parse(readFileSync(packageJson, 'utf8')) as Record<string, unknown>
  const out: About = { version: visible(typeof pkg.version === 'string' ? pkg.version : '', MAX_VERSION, 'version') }
  const author = authorName(pkg.author)
  if (author) out.author = visible(author, MAX_AUTHOR, 'author')
  if (typeof pkg.license === 'string' && pkg.license) out.license = license(pkg.license)
  if (typeof pkg.homepage === 'string' && pkg.homepage) out.homepage = homepage(pkg.homepage)
  return out
}
