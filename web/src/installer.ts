import { computed, ref } from 'vue'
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

export const installed = ref<Set<string> | null>(null)

export async function loadInstaller(): Promise<void> {
  const { data } = await api.GET('/plugins/installer')
  installed.value = data ? new Set(data.installed.map((i) => i.id)) : null
}

const RUNNING: FlowView['status'][] = ['preparing', 'installing', 'removing']
const ATTENTION: FlowView['status'][] = ['findings', 'failed', 'expired']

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

export const jobs = ref<FlowView[]>([])
export const visibleJobs = computed(() => jobs.value.filter((j) => j.kind !== 'uninstall' && (running(j) || ATTENTION.includes(j.status))))
export const attention = computed(() => visibleJobs.value.filter((j) => ATTENTION.includes(j.status)).length)
let timer: ReturnType<typeof setTimeout> | undefined

export async function loadJobs(): Promise<void> {
  clearTimeout(timer)
  const { data } = await api.GET('/plugins/install')
  jobs.value = data ?? []
  if (jobs.value.some(running)) timer = setTimeout(() => void loadJobs(), 2000)
}

export function stopJobs(): void {
  clearTimeout(timer)
  jobs.value = []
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
