import { onBeforeUnmount, ref, watch } from 'vue'
import { api, type LogEntry, type LogLevel } from './api/client'
import { live } from './live'
import { latest, throttled } from './throttle'

export interface LogQuery {
  plugin?: string
  entry?: string
  level?: LogLevel
  limit?: number
}

export const REFRESH_MS = 1000

export function useLogs(query: () => LogQuery) {
  const logs = ref<LogEntry[]>([])
  const loaded = ref(false)
  const load = latest(
    async () => (await api.GET('/logs', { params: { query: query() } })).data ?? [],
    (data) => {
      logs.value = data
      loaded.value = true
    },
  )
  const refresh = throttled(load, REFRESH_MS)

  watch(query, load, { immediate: true, deep: true })
  watch(() => live.logsRevision, refresh.schedule)
  onBeforeUnmount(refresh.cancel)
  return { logs, loaded }
}
