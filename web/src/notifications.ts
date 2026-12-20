import { ref } from 'vue'
import { api, type Schemas } from './api/client'
import { pluginTitle } from './integrations'
import { t, type Key, type Lang } from './i18n'
import { latest } from './throttle'

export type Notification = Schemas['Notification']

const CODES: Record<string, Key> = {
  install_running: 'notice.installRunning',
  install_review: 'notice.installReview',
  install_failed: 'notice.installFailed',
  install_expired: 'notice.installExpired',
  update_available: 'notice.updateAvailable',
  update_done: 'notice.updateDone',
  update_failed: 'notice.updateFailed',
}

export const PAGE = 5
export const notifications = ref<Notification[]>([])

export const loadNotifications = latest(
  async () => (await api.GET('/notifications')).data,
  (data) => {
    if (data) notifications.value = data
  },
)

export async function dismissNotification(id: number): Promise<boolean> {
  const { response } = await api.POST('/notifications/{id}/dismiss', { params: { path: { id } } })
  if (response.ok || response.status === 404) notifications.value = notifications.value.filter((n) => n.id !== id)
  return response.ok
}

export function noticeText(n: Notification, lang: Lang): string {
  if (n.title) return (lang === 'it' && n.title.it) || n.title.en
  const key = n.code ? CODES[n.code] : undefined
  if (!key) return t('notice.other')
  const arg = (name: string) => (typeof n.args?.[name] === 'string' ? (n.args[name] as string) : '')
  return t(key, { name: pluginTitle(arg('id')), version: arg('version'), from: arg('from') })
}

export function ago(changed: number, now: number, lang: Lang): string {
  const minutes = Math.floor((now - changed) / 60_000)
  if (minutes < 60) return t('inbox.minutes', { n: Math.max(1, minutes) })
  if (minutes < 24 * 60) return t('inbox.hours', { n: Math.floor(minutes / 60) })
  if (minutes < 48 * 60) return t('inbox.yesterday')
  return new Date(changed).toLocaleDateString(lang, { day: 'numeric', month: 'short' })
}

export const LEVEL_ICON = { info: 'info', warning: 'warn', error: 'err' } as const
