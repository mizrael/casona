<script setup lang="ts">
import { computed } from 'vue'
import { t } from '../i18n'
import { pluginTitle } from '../integrations'
import { formatMetric, measuredAt, metricValue, reading, sampleStatus, type Metric, type Metrics } from '../metrics'
import Icon from './Icon.vue'

const props = defineProps<{ source: Metric; title?: string | null; snapshot?: Metrics }>()
const service = computed(() => reading(props.snapshot, props.source.plugin))
const metric = computed(() => metricValue(service.value?.sample, props.source.key))
const status = computed(() => sampleStatus(service.value))
const target = computed(() => ({ name: 'resources', params: { plugin: props.source.plugin === 'core' ? '' : props.source.plugin } }))
</script>

<template>
  <h2>
    <RouterLink :to="target">
      <Icon name="cpu" />{{ title || `${pluginTitle(source.plugin)} · ${metric.label}` }}<span class="chev"><Icon name="next" /></span>
    </RouterLink>
  </h2>
  <div class="big value">{{ metric.value }}<small v-if="metric.value !== '—'"> {{ metric.unit }}</small></div>
  <template v-if="metric.percent != null">
    <div class="quota">{{ t('metrics.limit') }} {{ metric.limit }} <b>{{ formatMetric(metric.percent) }}%</b></div>
    <progress :aria-label="metric.label" max="100" :value="metric.percent" />
  </template>
  <div class="when">
    <Icon name="clock" />
    <template v-if="status || metric.value === '—'">{{ status || t('common.unavailable') }}</template>
    <template v-else-if="service?.sample">
      {{ measuredAt(service.age_ms) }} · {{ formatMetric(service.sample.interval_ms / 1000) }} s · {{ source.plugin === 'core' ? 'Core' : 'SDK' }}
    </template>
  </div>
</template>

<style scoped>
.chev { margin-left: auto; display: flex; }
h2 .i { color: var(--accent); }
.w .big.value { font-size: clamp(44px, 6vw, 72px); overflow-wrap: anywhere; }
.when, .quota { display: flex; align-items: center; gap: 7px; font-weight: 600; color: var(--muted); font-size: 14px; }
.quota { margin-bottom: 8px; }
.quota b { margin-left: auto; color: var(--ink); }
.when { margin-top: 14px; }
.when .i { width: 17px; height: 17px; }
</style>
