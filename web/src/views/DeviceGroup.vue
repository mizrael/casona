<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import StatusDot from '../components/StatusDot.vue'
import { deviceIcon } from '../devices'
import { t } from '../i18n'
import { pluginTitle } from '../integrations'
import { useInventory } from '../inventory'
import { deviceEntities } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { useLogs } from '../logs'
import { byName, roomIcon, roomOf } from '../rooms'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.entry))
const { entries, loaded, devicesOf, health } = useInventory()
const entry = computed(() => entries.value.find((e) => e.id === id.value))
usePageTitle(() => entry.value?.title)
const state = computed(() => (entry.value ? health(entry.value) : 'idle'))
const rows = computed(() =>
  byName(devicesOf(id.value)).map((d) => {
    const first = deviceEntities(d.id, live.entities.values())[0]
    return { device: d, icon: deviceIcon(d, first), room: roomOf(layout.rooms, d) }
  }),
)
const { logs } = useLogs(() => ({ entry: id.value, level: 'error', limit: 1 }))
const problem = computed(() => (state.value === 'bad' ? logs.value[0] : undefined))
const error = ref('')

async function remove() {
  const { response, error: e } = await api.DELETE('/entries/{id}', { params: { path: { id: id.value } } })
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  await router.push({ name: 'devices' })
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'devices' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1 v-if="entry">
        <span :class="['mono', entry.plugin]" aria-hidden="true">{{ pluginTitle(entry.plugin).charAt(0) }}</span>{{ entry.title }}
      </h1>
    </header>
    <RouterLink v-if="problem && entry" class="errbox" role="alert" :to="{ name: 'logs', query: { plugin: entry.plugin } }">
      <Icon name="err" />{{ problem.message }}<span class="icon-btn" aria-hidden="true"><Icon name="log" /></span>
    </RouterLink>
    <section v-if="rows.length" class="card">
      <div v-for="r in rows" :key="r.device.id" class="row device-row">
        <RouterLink :to="{ name: 'device', params: { id: r.device.id } }">
          <span class="ico"><Icon :name="r.icon" /></span>
          <span class="name">{{ r.device.name }}<small class="where"><Icon v-if="r.room" :name="roomIcon(r.room)" />{{ r.room?.name ?? t('rooms.none') }}</small></span>
          <StatusDot :health="r.device.available ? 'ok' : 'bad'" />
        </RouterLink>
        <RouterLink class="edit-device" :to="{ name: 'device-edit', params: { id: r.device.id }, state: { fromDevice: true } }" :aria-label="t('device.edit', { name: r.device.name })">
          <Icon name="edit" />{{ t('common.edit') }}
        </RouterLink>
      </div>
    </section>
    <div v-else-if="loaded && entry" class="empty small" role="img" :aria-label="t('devices.empty')"><Icon name="cpu" /></div>
    <p class="error" role="alert">{{ error }}</p>
    <div v-if="entry" class="center remove">
      <ConfirmButton big :label="t('common.remove')" :confirm="t('common.removeName', { name: entry.title })" @confirm="remove" />
    </div>
  </main>
</template>
