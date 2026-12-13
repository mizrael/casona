export const MIN_PASSPHRASE = 16

export function strength(passphrase: string): number {
  const chars = [...passphrase]
  if (chars.length === 0) return 0
  if (chars.length < MIN_PASSPHRASE || new Set(chars).size < 6) return 1
  if (chars.length < 20) return 2
  if (chars.length < 28) return 3
  return 4
}

export function fileName(disposition: string | null, fallback: string): string {
  const match = disposition?.match(/filename="([A-Za-z0-9._-]+)"/)
  return match ? match[1] : fallback
}

export function exportName(at: number): string {
  const d = new Date(at)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `casona-${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}.casona`
}

export function size(bytes: number): string {
  return bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`
}

export async function base64(file: Blob): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer())
  let binary = ''
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(binary)
}

export const WRONG_PASSPHRASE = 'Wrong passphrase'

export const word = <T extends string>(n: number, one: T, many: T): T => (n === 1 ? one : many)
