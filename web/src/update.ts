import type { Schemas } from './api/client'
import type { Key } from './i18n'
import type { IconName } from './icons'

export type UpdateStatus = Schemas['UpdateStatus']
export type Run = Schemas['UpdateRun']

export const BACKUP_FRESH_MS = 24 * 3600 * 1000
export const CHECK_MIN_MS = 400

export const STEPS: { key: Key; icon: IconName }[] = [
  { key: 'update.verify', icon: 'shield' },
  { key: 'update.download', icon: 'download' },
  { key: 'update.backup', icon: 'box' },
  { key: 'update.install', icon: 'hammer' },
  { key: 'update.restart', icon: 'power' },
]

const STEP_OF: Record<Run['stage'], number> = {
  verify: 0,
  download: 1,
  backup: 2,
  install: 3,
  restart: 4,
  rollback: 4,
  done: 5,
}

export function step(run: Run): number {
  return STEP_OF[run.stage]
}

export function needsBackup(lastExport: number | null | undefined, now: number): boolean {
  return !lastExport || now - lastExport > BACKUP_FRESH_MS
}

const FINAL = new Set(['bad_signature', 'not_newer', 'not_release', 'invalid_file', 'rollback_failed', 'start_failed', 'throttled'])

export function retryable(code: string | null | undefined): boolean {
  return !FINAL.has(code ?? '')
}

const REASONS: Record<string, { key: Key; icon: IconName }> = {
  start_failed: { key: 'update.notStarted', icon: 'power' },
  bad_signature: { key: 'update.badSignature', icon: 'shield' },
  download_failed: { key: 'update.downloadFailed', icon: 'download' },
  pull_failed: { key: 'update.downloadFailed', icon: 'download' },
  no_space: { key: 'update.noSpace', icon: 'box' },
  backup_failed: { key: 'update.backupFailed', icon: 'box' },
  busy: { key: 'update.busy', icon: 'clock' },
  throttled: { key: 'update.busy', icon: 'clock' },
}

export function reason(code: string | null | undefined): { key: Key; icon: IconName } {
  return REASONS[code ?? ''] ?? { key: 'common.error', icon: 'warn' }
}

export function running(status: UpdateStatus): boolean {
  return !!status.run && !status.run.result
}

export type Phase = 'running' | 'failed' | 'available' | 'latest'

export function phase(status: UpdateStatus): Phase {
  const r = status.run
  if (r && !r.result) return 'running'
  if (r?.result && r.result !== 'updated') return 'failed'
  return status.latest ? 'available' : 'latest'
}

export function finished(before: UpdateStatus | undefined, after: UpdateStatus): boolean {
  return !!before && running(before) && after.run?.result === 'updated'
}

export type Mark = 'ok' | 'run' | 'bad' | 'wait'

export function marks(run: Run): Mark[] {
  const at = step(run)
  return STEPS.map((_, i) => (i < at ? 'ok' : i === at ? (run.stage === 'rollback' ? 'bad' : 'run') : 'wait'))
}

export function notesUrl(version: string): string {
  return `https://github.com/mizrael/casona/releases/tag/v${version}`
}

export async function atLeast<T>(task: Promise<T>, ms: number): Promise<T> {
  const [result] = await Promise.allSettled([task, new Promise((done) => setTimeout(done, ms))])
  if (result.status === 'rejected') throw result.reason
  return result.value
}
