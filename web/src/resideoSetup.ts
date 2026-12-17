import { t, type Key } from './i18n'
import type { IconName } from './icons'

export type ResideoMethod = 'password' | 'browser' | 'token'

interface Method {
  method: ResideoMethod
  icon: IconName
  label: string
  first: boolean
}

const BLOCKED: Record<string, Key> = {
  'Resideo asked for a CAPTCHA: sign in with your browser': 'resideo.captcha',
  'Resideo blocked sign-in after too many attempts: sign in with your browser': 'resideo.locked',
  "Resideo's sign-in page did not answer as expected: sign in with your browser": 'resideo.flow',
}
const CALLBACK = '/ios/com.resideo.firstalert/callback'
const ORIGINS = ['https://login.resideo.com', 'https://fake-resideo']

export function resideoBlocked(error: string): string | null {
  const key = BLOCKED[error]
  return key ? t(key) : null
}

export function resideoMethods(error: string): Method[] {
  const blocked = error in BLOCKED
  const methods: Method[] = [
    { method: 'password', icon: 'user', label: t('resideo.password'), first: false },
    { method: 'browser', icon: 'ext', label: t('resideo.browser'), first: blocked },
    { method: 'token', icon: 'key', label: t('resideo.token'), first: false },
  ]
  return blocked ? [methods[1], methods[2], methods[0]] : methods
}

export function resideoSignIn(schema: Record<string, unknown>): string | null {
  const raw = schema['x-sign-in']
  if (typeof raw !== 'string') return null
  let url: URL
  try {
    url = new URL(raw)
  } catch {
    return null
  }
  const back = url.searchParams.getAll('redirect_uri')
  const ok = ORIGINS.includes(url.origin) && !url.username && !url.password && url.pathname === '/authorize'
    && back.length === 1 && back[0] === url.origin + CALLBACK
  return ok ? url.href : null
}

export function resideoLabels(): Record<string, string> {
  return {
    email: t('resideo.email'),
    password: t('resideo.passwordField'),
    redirect: t('resideo.redirect'),
    refresh_token: t('resideo.tokenField'),
  }
}
