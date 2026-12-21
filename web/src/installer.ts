import { ref } from 'vue'
import { api, type Schemas } from './api/client'
import { t, type Key } from './i18n'

export type Scan = Schemas['Scan']
export type FlowView = Schemas['FlowView']
export type Severity = Schemas['Severity']
export type Installed = Schemas['Installed']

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

export function sourceHost(source: string | null | undefined): string {
  return source ? new URL(source).host : ''
}

export function shortDigest(digest: string | null | undefined): string {
  return digest ? digest.slice(0, 'sha256:'.length + 12) : ''
}

export function ageDays(built: string | null | undefined, now = Date.now()): number | null {
  if (!built) return null
  const at = Date.parse(built)
  return Number.isNaN(at) ? null : Math.max(0, Math.floor((now - at) / 86_400_000))
}

export function httpsParts(value: string | null | undefined): { href: string; host: string; path: string } | null {
  if (!value) return null
  let url: URL
  try {
    url = new URL(value)
  } catch {
    return null
  }
  if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash) return null
  return { href: url.href, host: url.host, path: url.pathname === '/' ? '' : url.pathname }
}

export const installed = ref<Map<string, Installed> | null>(null)
export const builtIn = ref<Set<string>>(new Set())
export const removed = ref<string[]>([])

export async function loadInstaller(): Promise<void> {
  const { data } = await api.GET('/plugins/installer')
  installed.value = data ? new Map(data.installed.map((i) => [i.id, i])) : null
  builtIn.value = new Set(data?.built_in ?? [])
  removed.value = data?.removed ?? []
}

const RUNNING: FlowView['status'][] = ['preparing', 'installing', 'removing']

export const running = (view: FlowView) => RUNNING.includes(view.status)

export async function pollFlow(flow: string, stop: () => boolean, tick?: (view: FlowView) => void): Promise<FlowView | null> {
  for (;;) {
    const { data } = await api.GET('/plugins/install/{flow}', { params: { path: { flow } } })
    if (!data || stop()) return data ?? null
    if (!running(data)) return data
    tick?.(data)
    await new Promise((resolve) => setTimeout(resolve, 1000))
  }
}

export type Mark = 'wait' | 'run' | 'ok'
export type StageKey = 'install.download' | 'install.scan' | 'install.start'

export function stageKey(view: FlowView): StageKey {
  if (view.status === 'installing') return 'install.start'
  return view.status === 'preparing' && view.stage === 'scan' ? 'install.scan' : 'install.download'
}

export function stages(view: FlowView): { key: StageKey; mark: Mark; percent: number | null }[] {
  const order: StageKey[] = ['install.download', 'install.scan', 'install.start']
  const current = order.indexOf(stageKey(view))
  return order.map((key, i) => ({
    key,
    mark: i < current ? 'ok' : i === current ? 'run' : 'wait',
    percent: key === 'install.download' && i === current && view.status === 'preparing' ? (view.percent ?? null) : null,
  }))
}
