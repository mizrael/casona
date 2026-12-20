<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { api, type AddressStatus, type Schemas } from '../api/client'
import { SUFFIX } from '../address'
import Icon from '../components/Icon.vue'
import ResourcePair from '../components/ResourcePair.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { locale, t } from '../i18n'
import { localTime, resolution } from '../metricHistory'
import { useMetrics } from '../metrics'
import { useRecognition } from '../recognition'

const backup = ref<Schemas['BackupStatus']>()
const latest = ref<string | null>(null)
const updates = ref(false)
const { snapshot, error: metricsError } = useMetrics(() => true, () => ({ range: 600, plugin: 'linux' }))
const history = computed(() => snapshot.value?.history)
const address = ref<AddressStatus | null>(null)
const { status, refresh, error } = useRecognition()
const configured = computed(() => status.value?.managed || !!status.value?.settings.origin)
const subtitle = computed(() => {
  if (!configured.value) return t('recognition.unset')
  if (!status.value?.online) return t('common.offline')
  const lang = status.value.settings.language
  return lang === 'it' ? 'Italiano' : lang === 'en' ? 'English' : t('recognition.autoLabel')
})
let timer: ReturnType<typeof setInterval>

onMounted(async () => {
  void refresh()
  timer = setInterval(refresh, 30000)
  void api.GET('/update').then(({ data }) => {
    updates.value = !!data
    latest.value = data?.latest ?? null
  })
  const [result, secure] = await Promise.all([api.GET('/backup'), api.GET('/address')])
  backup.value = result.data
  address.value = secure.data ?? null
})
onBeforeUnmount(() => clearInterval(timer))

const day = (at: number) => new Date(at).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <RouterLink class="card summary" :to="{ name: 'resources' }">
      <div class="row">
        <span class="ico on"><Icon name="gauge" /></span>
        <span class="name">{{ t('title.resources') }}<small>{{ metricsError || t('metrics.linux') }}</small></span>
        <span class="chev"><Icon name="next" /></span>
      </div>
      <ResourcePair :host="snapshot" :history="history" linked />
      <div v-if="history" class="axis">
        <span>{{ localTime(history.start, false) }}</span>
        <span>10 min · {{ resolution(history) }}</span>
        <span>{{ localTime(history.end, false) }}</span>
      </div>
      <small v-else-if="snapshot">{{ t('metrics.historyUnavailable') }}</small>
    </RouterLink>
    <RouterLink class="card row" :to="{ name: 'recognition' }">
      <span :class="['ico', { on: status?.online, bad: configured && !status?.online }]"><Icon name="wave" /></span>
      <span class="name">{{ t('title.recognition') }}<small v-if="error || status">{{ error || subtitle }}</small></span>
      <span v-if="configured && !error" :class="['sdot', { bad: !status?.online }]" role="img" :aria-label="t(status?.online ? 'common.online' : 'common.offline')"></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
    <RouterLink v-if="address" class="card row" :to="{ name: 'address' }">
      <span :class="['ico', { on: address.name }]"><Icon name="globe" /></span>
      <span class="name">
        {{ address.name ? `${address.name}${SUFFIX}` : t('title.address') }}
        <small v-if="address.expires" class="where"><Icon name="lock" />{{ day(address.expires) }}</small>
      </span>
      <span v-if="address.name" :class="['sdot', address.ok ? '' : 'bad']" role="img" :aria-label="address.ok ? t('common.ok') : t('common.error')"></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
    <RouterLink class="card row" :to="{ name: 'backup' }">
      <span class="ico"><Icon name="download" /></span>
      <span class="name">{{ t('title.backup') }}<small v-if="backup?.last_export">{{ day(backup.last_export.at) }}</small></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
    <RouterLink class="card row" :to="{ name: 'logs' }">
      <span class="ico"><Icon name="log" /></span>
      <span class="name">{{ t('title.logs') }}</span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
    <component :is="updates ? RouterLink : 'footer'" v-if="backup?.core_version" :to="updates ? { name: 'update' } : undefined" class="version">
      Casona v{{ backup.core_version }}<template v-if="backup.core_revision"> · {{ backup.core_revision }}</template>
      <span v-if="latest" class="pill hot"><Icon name="up" />{{ latest }}</span>
    </component>
  </main>
</template>

<style scoped>
.summary { display: block; margin-bottom: 12px; }
.summary .row { padding: 0; min-height: 44px; }
.summary > small { display: block; margin-top: 10px; color: var(--muted); }
.ico.bad { background: #fbecea; color: #a3251a; }
.version { display: flex; justify-content: center; align-items: center; gap: 10px; min-height: 48px; margin-top: 16px; border-radius: 14px; color: var(--muted); font-size: 14px; font-weight: 500; }
a.version:hover { background: var(--card); }
.version .pill .i { width: 16px; height: 16px; }
</style>
