<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { api, type AddressStatus, type Schemas } from '../api/client'
import { SUFFIX } from '../address'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import UpdateCard from '../components/UpdateCard.vue'
import { locale, t } from '../i18n'
import { formatMetric, useMetrics } from '../metrics'
import { useRecognition } from '../recognition'

const backup = ref<Schemas['BackupStatus']>()
const { snapshot, error: metricsError } = useMetrics()
const address = ref<AddressStatus | null>(null)
const { status, refresh, error } = useRecognition()
const configured = computed(() => status.value?.managed || !!status.value?.settings.origin)
const gib = (bytes?: number | null) => formatMetric(bytes == null ? null : bytes / 1024 ** 3, 1)
const performance = computed(() => {
  if (metricsError.value) return metricsError.value
  const s = snapshot.value
  if (!s) return ''
  return t('system.performance', { cpu: formatMetric(s.cpu_percent), used: gib(s.used_bytes), total: gib(s.total_bytes) })
})
const voice = computed(() => {
  if (error.value) return error.value
  if (!status.value) return ''
  if (!configured.value) return t('recognition.unset')
  if (!status.value.online) return t('common.offline')
  const lang = status.value.settings.language
  return lang === 'it' ? 'Italiano' : lang === 'en' ? 'English' : t('recognition.autoLabel')
})
const voiceDown = computed(() => !!error.value || (configured.value && status.value?.online === false))
let timer: ReturnType<typeof setInterval>

onMounted(async () => {
  void refresh()
  timer = setInterval(refresh, 30000)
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
    <UpdateCard v-if="backup" :version="backup.core_version" :last-export="backup.last_export?.at" />
    <section class="card list">
      <RouterLink class="row" :to="{ name: 'resources' }">
        <span class="name">{{ t('title.resources') }}<small :class="{ bad: metricsError }">{{ performance }}</small></span>
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
      <RouterLink class="row" :to="{ name: 'recognition' }">
        <span class="name">{{ t('title.recognition') }}<small :class="{ bad: voiceDown }">{{ voice }}</small></span>
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
      <RouterLink v-if="address" class="row" :to="{ name: 'address' }">
        <span class="name">
          {{ t('title.address') }}
          <small v-if="address.name" :class="{ bad: !address.ok }">
            {{ address.ok ? '' : `${t('common.error')}: ` }}{{ address.name }}{{ SUFFIX }}
          </small>
          <small v-if="address.expires">{{ t('address.expires', { date: day(address.expires) }) }}</small>
        </span>
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
      <RouterLink class="row" :to="{ name: 'backup' }">
        <span class="name">{{ t('title.backup') }}<small v-if="backup?.last_export">{{ t('system.backup', { date: day(backup.last_export.at) }) }}</small></span>
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
      <RouterLink class="row" :to="{ name: 'logs' }">
        <span class="name">{{ t('title.logs') }}</span>
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
    </section>
  </main>
</template>

<style scoped>
.name small.bad { color: #a3251a; font-weight: 600; }
</style>
