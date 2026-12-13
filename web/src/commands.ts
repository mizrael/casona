import { ref } from 'vue'
import { api, errorText } from './api/client'
import { t } from './i18n'

export const commandError = ref('')

export async function command(entity: string, name: string, data: Record<string, unknown> = {}): Promise<boolean> {
  commandError.value = ''
  const { error, response } = await api.POST('/entities/{id}/commands/{name}', {
    params: { path: { id: entity, name } },
    body: data as never,
  })
  if (response.ok) return true
  commandError.value = response.status === 504 ? t('common.noAnswer') : errorText(error)
  return false
}
