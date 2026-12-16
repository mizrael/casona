<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { api, type AddressStatus } from '../api/client'
import { SUFFIX } from '../address'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { locale, t } from '../i18n'
import { useRecognition } from '../recognition'

const last = ref<number | null>(null)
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
  const [backup, secure] = await Promise.all([api.GET('/backup'), api.GET('/address')])
  last.value = backup.data?.last_export?.at ?? null
  address.value = secure.data ?? null
})
onBeforeUnmount(() => clearInterval(timer))

const day = (at: number) => new Date(at).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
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
      <span class="name">{{ t('title.backup') }}<small v-if="last">{{ day(last) }}</small></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
  </main>
</template>

<style scoped>
.ico.bad { background: #fbecea; color: #a3251a; }
</style>
