<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type AddressStatus } from '../api/client'
import { SUFFIX } from '../address'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { locale, t } from '../i18n'

const last = ref<number | null>(null)
const address = ref<AddressStatus | null>(null)

onMounted(async () => {
  const [backup, secure] = await Promise.all([api.GET('/backup'), api.GET('/address')])
  last.value = backup.data?.last_export?.at ?? null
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
      <span class="name">{{ t('title.backup') }}<small v-if="last">{{ day(last) }}</small></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
  </main>
</template>
