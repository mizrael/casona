import { t } from './i18n'
import type { IconName } from './icons'

interface Guide {
  icon: IconName
  heading: string
  body: string
  path?: string
  hint?: string
  link?: { href: string; label: string }
  labels?: Record<string, string>
  retry?: boolean
  blocked?: boolean
}

export function tapoGuide(schema: Record<string, unknown>, error: string): Guide | null {
  const kind = schema['x-tapo']
  if ((kind === 'host' || kind === 'camera') && error === 'Direct setup is unavailable for Tapo C410') {
    return {
      icon: 'video', heading: t('tapo.unavailable'), body: t('tapo.c410'), blocked: true,
      link: { href: 'https://www.tp-link.com/us/support/faq/4465/', label: t('tapo.streamGuide') },
    }
  }
  if (kind === 'host') {
    const retry = error === 'Device not identified'
    return {
      icon: 'wifi', heading: t(retry ? 'tapo.unknown' : 'tapo.find'), body: t(retry ? 'tapo.checkIp' : 'tapo.enterIp'),
      labels: { host: t('tapo.ip') }, retry,
    }
  }
  if (kind === 'camera') {
    const retry = error === 'Camera sign-in refused'
    return {
      icon: 'video', heading: t(retry ? 'tapo.cameraRefused' : 'tapo.cameraAccount'), body: t('tapo.liveView'),
      path: t('tapo.cameraPath'), hint: t(retry ? 'tapo.checkCamera' : 'tapo.createCamera'),
      link: { href: 'https://www.tp-link.com/us/support/faq/2790/', label: t('tapo.cameraGuide') },
      labels: { account: t('tapo.username'), password: t('tapo.cameraPassword') }, retry,
    }
  }
  if (kind === 'cloud') {
    const retry = error === 'Tapo cloud sign-in refused'
    return {
      icon: 'lock', heading: t(retry ? 'tapo.cloudRefused' : 'tapo.cloudPassword'), body: t('tapo.privacy'),
      labels: { cloud_password: t('tapo.cloudPassword') }, retry,
    }
  }
  if (kind !== 'hub' && kind !== 'plug' && kind !== 'dimmer') return null
  const retry = error === 'TP-Link sign-in refused'
  const heading = kind === 'hub' ? t(retry ? 'tapo.hubRefused' : 'tapo.hubOwner') : t(retry ? 'tapo.refused' : 'tapo.owner')
  return {
    icon: kind === 'hub' ? 'cpu' : 'plug', heading,
    body: t(retry ? 'tapo.checkOwner' : 'tapo.ownerAccount'), path: t('tapo.compatibilityPath'),
    hint: retry ? t('tapo.warning') : undefined,
    link: { href: 'https://www.tp-link.com/us/support/faq/4416/', label: t('tapo.compatibilityGuide') },
    labels: { email: t('tapo.email'), password: t('tapo.password') }, retry,
  }
}
