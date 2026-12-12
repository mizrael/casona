export const SUFFIX = '.duckdns.org'

const NAME = /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/
const TOKEN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i
const DAY = 24 * 3600 * 1000

export function cleanName(text: string): string {
  const name = text.trim().toLowerCase()
  return name.endsWith(SUFFIX) ? name.slice(0, -SUFFIX.length) : name
}

export function validName(name: string): boolean {
  return NAME.test(name)
}

export function validToken(token: string): boolean {
  return TOKEN.test(token.trim())
}

export function privateIp(text: string): boolean {
  const parts = text.trim().split('.')
  if (parts.length !== 4 || !parts.every((p) => /^\d{1,3}$/.test(p) && Number(p) <= 255)) return false
  const [a, b] = parts.map(Number)
  return a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168)
}

export function lanIp(hostname: string): string {
  return privateIp(hostname) ? hostname : ''
}

export function addressUrl(name: string, port: string): string {
  return `https://${name}${SUFFIX}${port && port !== '443' ? `:${port}` : ''}`
}

export function rebindLine(name: string): string {
  return `rebind-domain-ok=/${name}${SUFFIX}/`
}

export function certLabel(expires: number, now: number): string {
  const day = new Date(expires).toLocaleDateString([], { day: 'numeric', month: 'short' })
  return `${day} · ${Math.max(0, Math.floor((expires - now) / DAY))} d`
}

export async function reachable(url: string, nonce: string, timeout = 8000, get: typeof fetch = fetch): Promise<boolean> {
  try {
    const res = await get(`${url}/api/v1/address/ping`, {
      mode: 'cors',
      credentials: 'omit',
      cache: 'no-store',
      redirect: 'error',
      signal: AbortSignal.timeout(timeout),
    })
    if (!res.ok) return false
    const body: unknown = await res.json()
    return typeof body === 'object' && body !== null && 'nonce' in body && body.nonce === nonce
  } catch {
    return false
  }
}
