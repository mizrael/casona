<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import Icon from '../components/Icon.vue'
import MetricBars from '../components/MetricBars.vue'
import MetricRange from '../components/MetricRange.vue'
import ResourcePair from '../components/ResourcePair.vue'
import { deviceRows, deviceTree } from '../deviceTree'
import { t } from '../i18n'
import { pluginTitle } from '../integrations'
import { layout } from '../layout'
import { live } from '../live'
import { duration, metricRange } from '../metricHistory'
import { formatMetric, measuredAt, metricValue, sampleStatus, useMetrics, type Sample } from '../metrics'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const plugin = computed(() => String(route.params.plugin ?? ''))
const selection = computed(() => metricRange(route.query))
const title = computed(() => plugin.value ? pluginTitle(plugin.value) : t('title.resources'))
usePageTitle(() => title.value)
const page = ref(0)
const rows = computed(() => {
  if (!plugin.value) return []
  const devices = [...live.devices.values()].filter((d) => d.plugin === plugin.value)
  return deviceTree(deviceRows(devices, live.entities.values(), layout.rooms)).branches.flatMap(({ root, children }) => [
    { ...root, child: false }, ...children.map((r) => ({ ...r, child: true })),
  ])
})
const pageSize = 20
const pages = computed(() => Math.ceil(rows.value.length / pageSize))
watch(plugin, () => (page.value = 0))
watch(pages, (n) => (page.value = Math.max(0, Math.min(page.value, n - 1))))
const visible = computed(() => rows.value.slice(page.value * pageSize, (page.value + 1) * pageSize))
const devices = computed(() => visible.value.map((r) => r.device.id).join(','))
const { snapshot, error } = useMetrics(() => route.name === 'resources', () => ({
  ...selection.value,
  ...(plugin.value ? { plugin: plugin.value, devices: devices.value || undefined } : {}),
}))
const history = computed(() => snapshot.value?.history)
const activity = computed(() => new Map(snapshot.value?.devices.map((d) => [d.id, d.counts])))
const service = computed(() => snapshot.value?.services.find((s) => s.plugin === plugin.value))
const sample = computed(() => service.value?.sample)
const status = computed(() => sampleStatus(service.value))
const services = computed(() => snapshot.value ? [
  { plugin: 'core', online: true, sample: snapshot.value.core },
  ...snapshot.value.services,
] : [])
const dropped = computed(() => {
  if (plugin.value) return service.value?.dropped
  const data = snapshot.value
  if (!data?.core.interval_ms || data.truncated || data.services.some((s) => s.dropped == null)) return
  return data.services.reduce((total, s) => total + (s.dropped ?? 0), 0)
})
const interval = (s?: Sample | null) => s?.interval_ms ? `${formatMetric(s.interval_ms / 1000)} s` : '—'
const performance = computed(() => [
  { key: 'sent_bytes', label: t('metrics.sent'), value: formatMetric(sample.value?.sent_bytes == null ? null : sample.value.sent_bytes / 1024) },
  { key: 'suppressed', label: t('metrics.suppressed'), value: formatMetric(sample.value?.suppressed) },
  { key: 'peak', label: t('metrics.peak'), value: formatMetric(sample.value?.peak) },
  { key: 'dropped', label: t('metrics.dropped'), value: formatMetric(dropped.value) },
])
const gauges = ['cpu_cores', 'memory_bytes'] as const
const counters = ['states', 'events', 'commands'] as const
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="plugin ? { name: 'resources', params: { plugin: '' }, query: route.query } : { name: 'system' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1><span v-if="plugin" :class="['mono', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span>{{ title }}</h1>
      <RouterLink v-if="!plugin" class="storage" :to="{ name: 'metric-history', query: route.query }"><Icon name="clock" />{{ t('title.metricHistory') }}</RouterLink>
      <time v-else-if="service?.age_ms != null"><Icon name="clock" />{{ measuredAt(service.age_ms) }}</time>
    </header>
    <MetricRange :selection="selection" :history="history" @select="router.replace({ query: $event })" />
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <div v-else-if="!snapshot" class="empty" role="status" :aria-label="t('common.loading')"><Icon name="wifi" /></div>
    <template v-else>
      <p v-if="!history" role="status">{{ t('metrics.historyUnavailable') }}</p>
      <template v-if="!plugin">
        <section class="card">
          <h2><Icon name="monitor" />{{ t('metrics.linux') }}<span class="pill"><template v-if="snapshot.age_ms != null">{{ measuredAt(snapshot.age_ms) }} · </template>{{ interval(snapshot.core) }}</span></h2>
          <ResourcePair :host="snapshot" :history="history" />
        </section>
        <h3>{{ t('metrics.containers') }}<small>{{ snapshot.truncated ? t('metrics.partial') : t('metrics.services') }} · {{ interval(snapshot.core) }}</small></h3>
        <section class="card list">
          <div class="service headings"><span>{{ t('metrics.service') }}</span><span>CPU · {{ t('metrics.cores') }}</span><span>RAM · MiB</span></div>
          <component
            :is="s.plugin === 'core' ? 'div' : 'RouterLink'" v-for="s in services" :key="s.plugin" class="service"
            :to="s.plugin === 'core' ? undefined : { name: 'resources', params: { plugin: s.plugin }, query: route.query }"
          >
            <span class="identity">
              <span :class="['mono', s.plugin]" aria-hidden="true">{{ pluginTitle(s.plugin).charAt(0) }}</span>
              <span class="name">{{ pluginTitle(s.plugin) }}<small v-if="!s.sample">{{ sampleStatus(s) }}</small></span>
            </span>
            <span v-for="key in gauges" :key="key">
              {{ metricValue(s.sample, key).value }}
              <MetricBars v-if="history" :history="history" :source="s.plugin" :metric="key" :label="metricValue(s.sample, key).label" :linked="s.plugin !== 'core'" />
            </span>
            <span v-if="s.plugin !== 'core'" class="chev"><Icon name="next" /></span>
          </component>
        </section>
      </template>
      <template v-else>
        <section class="card">
          <h2><Icon name="box" />Container · {{ title }}<span class="pill">{{ status || 'SDK' }}</span></h2>
          <ResourcePair :sample="sample" :plugin="plugin" :history="history" />
        </section>
        <h3>{{ t('metrics.performance') }}<small>SDK · {{ interval(sample) }}<template v-if="history"> · {{ t('metrics.per', { step: duration(history.step_ms) }) }}</template></small></h3>
      </template>
      <section v-if="plugin" class="card performance">
        <div v-for="item in performance" :key="item.key">
          <small>{{ item.label }}</small>
          {{ item.value }} <span v-if="item.key === 'sent_bytes'">KiB</span>
          <MetricBars v-if="history" :history="history" :source="plugin" :metric="item.key" :label="item.label" />
        </div>
      </section>
      <section v-else class="card ingress">
        <div class="drops"><Icon name="filter" />{{ t('metrics.dropped') }}<b>{{ formatMetric(dropped) }}</b></div>
        <MetricBars v-if="history" :history="history" source="core" metric="dropped" :label="t('metrics.dropped')" />
      </section>
      <template v-if="plugin">
        <h3>{{ t('metrics.activity') }}<small>Core · {{ interval(snapshot.core) }}<template v-if="history"> · {{ t('metrics.per', { step: duration(history.step_ms) }) }}</template></small></h3>
        <section class="card list device-branch">
          <div class="activity headings"><span>{{ t('title.device') }}</span><span>{{ t('metrics.states') }}</span><span>{{ t('metrics.events') }}</span><span>{{ t('metrics.commands') }}</span></div>
          <div v-for="{ device, icon, child } in visible" :key="device.id" class="activity">
            <span :class="['identity', { child }]">
              <span class="ico"><Icon :name="icon" /></span>
              <span class="name">{{ device.name }}<small v-if="!activity.has(device.id)">{{ t('metrics.untracked') }}</small></span>
            </span>
            <span v-for="key in counters" :key="key">
              {{ formatMetric(activity.get(device.id)?.[key]) }}
              <MetricBars v-if="history" :history="history" :source="`device:${device.id}`" :metric="key" :label="`${device.name} · ${t(`metrics.${key}`)}`" />
            </span>
          </div>
          <p v-if="!visible.length" class="center">{{ t('devices.empty') }}</p>
        </section>
        <div v-if="pages > 1" class="pager">
          <button class="icon-btn" type="button" :aria-label="t('common.previous')" :disabled="page === 0" @click="page--"><Icon name="up" /></button>
          <span>{{ page + 1 }} / {{ pages }}</span>
          <button class="icon-btn" type="button" :aria-label="t('common.more')" :disabled="page + 1 >= pages" @click="page++"><Icon name="down" /></button>
        </div>
      </template>
    </template>
  </main>
</template>

<style scoped>
h1, h2, .identity, .performance div { overflow-wrap: anywhere; }
h2 { flex-wrap: wrap; }
h3 { margin: 18px 0 9px; }
h3 small, .pill, .drops b { margin-left: auto; }
time, .drops, .identity, .storage { display: flex; gap: 8px; align-items: center; }
.storage { color: var(--accent-ink); font-size: 15px; font-weight: 700; min-height: 44px; }
.storage .i { width: 18px; }
time, .drops { font-size: 14px; font-weight: 600; color: var(--muted); }
time .i, .chev .i, .drops .i { width: 19px; height: 19px; }
.list { padding: 4px 14px; --chart-height: 24px; }
.service, .activity { display: grid; align-items: center; gap: 8px; grid-template-columns: minmax(0, 1fr) 26% 26% 19px; min-height: 60px; padding: 10px 0; border-bottom: 1px solid var(--line); font-size: 16px; font-weight: 650; font-variant-numeric: tabular-nums; text-align: right; overflow-wrap: anywhere; }
.service:last-child, .activity:last-child { border-bottom: 0; }
.service > :first-child, .activity > :first-child { text-align: left; }
.identity .mono, .identity .ico { width: 35px; height: 35px; border-radius: 12px; font-size: 16px; }
.identity .name { font-size: 16px; }
.activity { grid-template-columns: minmax(0, 1fr) 19% 19% 21%; min-height: 55px; }
.activity .child { margin-left: 28px; }
.activity .child::before { top: -10px; height: calc(50% + 10px); }
.headings { font-size: 12px; min-height: 38px; color: var(--muted); }
.ingress { margin-top: 12px; --chart-height: 32px; }
.performance { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 18px; font-size: 24px; font-weight: 800; --chart-height: 36px; }
.performance span, .performance small { font-size: 14px; font-weight: 600; color: var(--muted); }
.performance small { display: block; margin-bottom: 4px; }
.drops b { font-size: 18px; color: var(--ink); }
@media (max-width: 480px) {
  .service, .activity { gap: 5px; }
  .identity .name { font-size: 14px; }
  .identity .ico, .identity .mono { width: 26px; height: 26px; border-radius: 9px; }
  .activity .child { margin-left: 14px; }
}
@media (max-width: 375px) {
  .top h1 { font-size: 22px; }
  .storage .i { display: none; }
  .list { padding: 4px 8px; }
  .headings { font-size: 11px; }
  .activity .ico { display: none; }
}
</style>
