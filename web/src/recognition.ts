import { ref } from 'vue'
import { privateIp } from './address'
import { api, errorText, type Schemas } from './api/client'
import { t, type Key, type Lang } from './i18n'

export function recognitionError({ origin, ip }: Schemas['Recognition']): Key | undefined {
  if (!origin && !ip) return
  if (!/^https:\/\/[^/?#@\\\s]+\/?$/i.test(origin) || !URL.canParse(origin)) return 'recognition.invalid'
  if (!privateIp(ip)) return 'address.notLan'
}

export function useRecognition() {
  const status = ref<Schemas['VoiceSettings']>()
  const busy = ref<'refresh' | 'save'>()
  const error = ref('')

  async function refresh() {
    if (busy.value) return
    busy.value = 'refresh'
    error.value = ''
    try {
      const { data, error: e } = await api.GET('/assistant/settings')
      if (data) status.value = data
      else error.value = errorText(e)
    } catch {
      error.value = t('common.error')
    } finally {
      busy.value = undefined
    }
  }

  async function save(body: Schemas['Recognition']) {
    busy.value = 'save'
    error.value = ''
    try {
      const { response, error: e } = await api.PUT('/assistant/settings', { body })
      if (!response.ok) error.value = errorText(e)
      return response.ok
    } catch {
      error.value = t('common.error')
      return false
    } finally {
      busy.value = undefined
    }
  }

  async function pick(language: Lang | null) {
    if (!status.value || busy.value) return
    const { managed, settings } = status.value
    const previous = settings.language ?? null
    if (language === previous) return
    settings.language = language
    if (managed && !await save({ origin: '', ip: '', language })) settings.language = previous
  }

  return { status, busy, error, refresh, save, pick }
}
