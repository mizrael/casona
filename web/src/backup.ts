import type { Schemas } from './api/client'
import { t, type Key } from './i18n'
import type { IconName } from './icons'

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

type Inspected = Schemas['Inspected']
type Issue = Schemas['BackupIssue']
type Section = Issue['section']
type Reason = Issue['reason']

export const TILES: readonly { count: keyof Schemas['Counts']; icon: IconName; one: Key; many: Key; sections: readonly Section[] }[] = [
  { count: 'users', icon: 'users', one: 'restore.user.one', many: 'restore.user.other', sections: ['users'] },
  { count: 'rooms', icon: 'house', one: 'restore.room.one', many: 'restore.room.other', sections: ['rooms'] },
  { count: 'dashboards', icon: 'layout', one: 'restore.dashboard.one', many: 'restore.dashboard.other', sections: ['dashboards'] },
  { count: 'automations', icon: 'zap', one: 'restore.automation.one', many: 'restore.automation.other', sections: ['automations'] },
  { count: 'connections', icon: 'plug', one: 'restore.connection.one', many: 'restore.connection.other', sections: ['connections'] },
  { count: 'tokens', icon: 'key', one: 'restore.token.one', many: 'restore.token.other', sections: ['tokens'] },
  { count: 'settings', icon: 'sliders', one: 'restore.setting.one', many: 'restore.setting.other', sections: ['devices', 'settings'] },
]

const SECTIONS: Record<Section, { icon: IconName; label: Key }> = {
  file: { icon: 'file', label: 'restore.file' },
  users: { icon: 'users', label: 'restore.user.other' },
  tokens: { icon: 'key', label: 'restore.token.other' },
  rooms: { icon: 'house', label: 'restore.room.other' },
  devices: { icon: 'devices', label: 'restore.device.other' },
  dashboards: { icon: 'layout', label: 'restore.dashboard.other' },
  automations: { icon: 'zap', label: 'restore.automation.other' },
  connections: { icon: 'plug', label: 'restore.connection.other' },
  settings: { icon: 'sliders', label: 'restore.setting.other' },
}

const REASONS: Record<Reason, Key> = {
  newer: 'restore.issue.newerDetail',
  unknown_section: 'restore.issue.unknownSection',
  unknown_fields: 'restore.issue.unknownFields',
  missing: 'restore.issue.missing',
  invalid: 'restore.issue.invalid',
  duplicate: 'restore.issue.duplicate',
  too_many: 'restore.issue.tooMany',
  room_cleared: 'restore.issue.roomCleared',
  widgets_dropped: 'restore.issue.widgetsDropped',
  home_auto: 'restore.issue.homeAuto',
  unavailable: 'restore.issue.unavailable',
}

const KEYS: readonly Reason[] = ['unknown_section', 'unknown_fields', 'missing']

export interface IssueView {
  icon: IconName
  title: string
  detail: string
  mono: boolean
}

export function issueView(issue: Issue, file: Inspected): IssueView {
  const { icon, label } = SECTIONS[issue.section]
  const title =
    issue.reason === 'newer' ? t('restore.issue.newer') : issue.reason === 'home_auto' ? t('restore.issue.home') : (issue.name ?? t(label))
  const detail = t(REASONS[issue.reason], { version: file.version, format: file.format, supported: file.supported })
  return { icon, title, detail, mono: KEYS.includes(issue.reason) && !!issue.name }
}

export const errorsIn = (issues: readonly Issue[], sections: readonly Section[]): number =>
  issues.filter((i) => i.level === 'error' && sections.includes(i.section)).length
