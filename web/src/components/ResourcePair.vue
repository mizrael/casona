<script setup lang="ts">
import { computed } from 'vue'
import { t } from '../i18n'
import type { MetricHistory } from '../metricHistory'
import { formatMetric, metricValue, ratio, type Metrics, type Sample } from '../metrics'
import MetricBars from './MetricBars.vue'

const props = defineProps<{ host?: Metrics; sample?: Sample | null; plugin?: string; history?: MetricHistory | null; linked?: boolean }>()
const readings = computed(() => {
  if (props.plugin) return (['cpu_cores', 'memory_bytes'] as const).map((key) => ({ key, ...metricValue(props.sample, key) }))
  const h = props.host
  const gib = (bytes?: number | null) => formatMetric(bytes == null ? null : bytes / 1024 ** 3, 1)
  return [
    { key: 'cpu_percent', label: 'CPU', value: formatMetric(h?.cpu_percent), unit: '%', percent: h?.cpu_percent, limit: null },
    { key: 'used_bytes', label: t('metrics.memory'), value: gib(h?.used_bytes), unit: 'GiB', percent: ratio(h?.used_bytes, h?.total_bytes), limit: gib(h?.total_bytes) },
  ]
})
</script>

<template>
  <div class="resource-pair">
    <div v-for="item in readings" :key="item.label">
      <div>{{ item.label }}<template v-if="item.unit === 'core'"> · {{ t('metrics.cores') }}</template></div>
      <div class="figure">
        {{ item.value }}<small v-if="item.value !== '—'"><template v-if="item.percent != null && item.limit"> / {{ item.limit }}</template>{{ item.unit === 'core' ? '' : item.unit === '%' ? '%' : ` ${item.unit}` }}</small>
      </div>
      <MetricBars v-if="history" :history="history" :source="plugin || 'linux'" :metric="item.key" :label="item.label" :linked="linked" />
      <progress v-else-if="item.percent != null" :aria-label="item.label" :value="item.percent" max="100" />
      <small v-if="plugin && item.percent != null">{{ t('metrics.ofLimit', { n: formatMetric(item.percent) }) }}</small>
    </div>
  </div>
</template>

<style scoped>
.resource-pair { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 18px; margin-top: 16px; font-size: 14px; font-weight: 600; color: var(--muted); overflow-wrap: anywhere; }
.figure { font-size: clamp(27px, 7.8vw, 38px); font-weight: 800; color: var(--ink); font-variant-numeric: tabular-nums; letter-spacing: -.035em; margin: 5px 0 9px; }
.figure small { font-size: .48em; color: var(--muted); font-weight: 600; letter-spacing: -.02em; }
.resource-pair > div > small { display: block; font-size: 13px; margin-top: 7px; }
.summary .figure { font-size: 28px; }
</style>
