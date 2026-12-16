<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type AddressStatus, type Schemas } from '../api/client'
import { SUFFIX } from '../address'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { locale, t } from '../i18n'

const backup = ref<Schemas['BackupStatus']>()
const address = ref<AddressStatus | null>(null)

onMounted(async () => {
  const [result, secure] = await Promise.all([api.GET('/backup'), api.GET('/address')])
  backup.value = result.data
  address.value = secure.data ?? null
})

const day = (at: number) => new Date(at).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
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
    <footer v-if="backup?.core_version">
      Casona v{{ backup.core_version }}<template v-if="backup.core_revision"> · {{ backup.core_revision }}</template>
    </footer>
  </main>
</template>

<style scoped>
footer { margin-top: 16px; text-align: center; color: var(--muted); font-size: 14px; font-weight: 500; }
</style>
