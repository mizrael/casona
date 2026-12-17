import { ref } from 'vue'
import { api, type Schemas } from './api/client'
import { t, type Key } from './i18n'

export type Scan = Schemas['Scan']
export type FlowView = Schemas['FlowView']
export type Severity = Schemas['Severity']

const ERRORS: Record<string, Key> = {
  invalid_url: 'install.badUrl',
  blocked_address: 'install.badUrl',
  fetch_failed: 'install.fetchFailed',
  too_large: 'install.badFile',
  invalid_file: 'install.badFile',
  not_pinned: 'install.notPinned',
  not_allowed: 'install.notAllowed',
  image_volumes: 'install.notAllowed',
  policy_failed: 'install.notAllowed',
  reserved: 'install.exists',
  exists: 'install.exists',
  has_connections: 'install.hasConnections',
  source_changed: 'install.sourceChanged',
  up_to_date: 'install.upToDate',
  pull_failed: 'install.pullFailed',
  start_failed: 'install.startFailed',
  no_space: 'install.noSpace',
  limit: 'install.limit',
  busy: 'install.busy',
}

export function installError(failure: unknown): string {
  const code = typeof failure === 'string' ? failure : failure && typeof failure === 'object' && 'error' in failure ? failure.error : ''
  return t(ERRORS[typeof code === 'string' ? code : ''] ?? 'common.error')
}

export const SEVERITY: Record<Severity, { key: Key; cls: string }> = {
  critical: { key: 'install.critical1', cls: 'c' },
  high: { key: 'install.high1', cls: 'h' },
  medium: { key: 'install.medium1', cls: 'm' },
  low: { key: 'install.low1', cls: 'l' },
}

export function sourceParts(source: string | null | undefined): { host: string; path: string } {
  if (!source) return { host: '', path: '' }
  const url = new URL(source)
  return { host: url.host, path: url.pathname.replace(/^\/+/, '') }
}

export function shortDigest(digest: string | null | undefined): string {
  return digest ? digest.slice(0, 'sha256:'.length + 12) : ''
}

export function ageDays(built: string | null | undefined, now = Date.now()): number | null {
  if (!built) return null
  const at = Date.parse(built)
  return Number.isNaN(at) ? null : Math.max(0, Math.floor((now - at) / 86_400_000))
}

export const installed = ref<Set<string> | null>(null)

export async function loadInstaller(): Promise<void> {
  const { data } = await api.GET('/plugins/installer')
  installed.value = data ? new Set(data.installed.map((i) => i.id)) : null
}

export async function pollFlow(flow: string, stop: () => boolean): Promise<FlowView | null> {
  for (;;) {
    const { data } = await api.GET('/plugins/install/{flow}', { params: { path: { flow } } })
    if (!data || stop()) return data ?? null
    if (!['preparing', 'installing', 'removing'].includes(data.status)) return data
    await new Promise((resolve) => setTimeout(resolve, 1000))
  }
}
