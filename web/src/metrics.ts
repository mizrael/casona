import { computed, onScopeDispose, ref, shallowRef, watch } from 'vue'
import { api, errorText, type Schemas } from './api/client'
import type { paths } from './api/schema'
import { locale, t } from './i18n'
import { isAdmin } from './session'

export type Metrics = Schemas['MetricsSnapshot']
export type Metric = Schemas['MetricSource']
export type Sample = Schemas['ResourceSample']
export const MIB = 1024 ** 2

type MetricsQuery = paths['/system/metrics']['get']['parameters']['query']

export function useMetrics(enabled = () => true, query: () => MetricsQuery = () => ({})) {
  const snapshot = shallowRef<Metrics>()
  const error = ref('')
  const visible = ref(!document.hidden)
  const visibility = () => (visible.value = !document.hidden)
  document.addEventListener('visibilitychange', visibility)
  onScopeDispose(() => document.removeEventListener('visibilitychange', visibility))
  watch([() => visible.value && isAdmin() && enabled(), computed(query)], ([active, selection], _, cleanup) => {
    snapshot.value = undefined
    error.value = ''
    if (!active) return
    const controller = new AbortController()
    const signal = controller.signal
    let timer: ReturnType<typeof setTimeout>
    cleanup(() => {
      clearTimeout(timer)
      controller.abort()
    })
    async function refresh() {
      try {
        const result = await api.GET('/system/metrics', {
          params: { query: selection },
          signal: AbortSignal.any([signal, AbortSignal.timeout(10_000)]),
        })
        if (signal.aborted) return
        snapshot.value = result.data
        error.value = result.data ? '' : errorText(result.error)
      } catch {
        if (signal.aborted) return
        snapshot.value = undefined
        error.value = t('common.error')
      }
      timer = setTimeout(refresh, 30_000)
    }
    void refresh()
  }, { immediate: true })
  return { snapshot, error }
}

export function formatMetric(value?: number | null, digits = 0) {
  if (value == null) return '—'
  const fmt = new Intl.NumberFormat(locale.value, { maximumFractionDigits: digits, minimumFractionDigits: digits })
  if (value > 0 && value < 0.5 * 10 ** -digits) return `<${fmt.format(10 ** -digits)}`
  return fmt.format(value)
}

export function ratio(value?: number | null, limit?: number | null) {
  return value != null && limit != null && limit > 0 ? 100 * value / limit : null
}

export function reading(snapshot: Metrics | undefined, plugin: string) {
  if (!snapshot) return
  if (plugin === 'core') return { sample: snapshot.core, age_ms: snapshot.age_ms, online: true }
  return snapshot.services.find((s) => s.plugin === plugin)
}

export function metricValue(sample: Sample | undefined | null, key: Metric['key']) {
  const cpu = key === 'cpu_cores'
  const value = sample?.[key]
  const limit = cpu ? sample?.cpu_limit : sample?.memory_limit
  const format = (v?: number | null) => cpu ? formatMetric(v, 2) : formatMetric(v == null ? null : v / MIB)
  return {
    label: cpu ? 'CPU' : t('metrics.memory'),
    unit: cpu ? 'core' : 'MiB',
    value: format(value),
    limit: format(limit),
    percent: ratio(value, limit),
  }
}

export function measuredAt(age?: number | null) {
  return age == null ? '' : new Date(Date.now() - age).toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit' })
}

export function sampleStatus(service?: { online: boolean; sample?: Sample | null; age_ms?: number | null }) {
  if (!service) return t('common.unavailable')
  if (!service.online) return t('common.offline')
  if (!service.sample) return t(service.age_ms == null ? 'common.unavailable' : 'metrics.stale')
  return ''
}
