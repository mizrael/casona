<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import Icon from '../components/Icon.vue'
import RemoveConnection from '../components/RemoveConnection.vue'
import HealthText from '../components/HealthText.vue'
import { deviceRows } from '../deviceTree'
import { t } from '../i18n'
import { deviceHealth, pluginTitle } from '../integrations'
import { useInventory } from '../inventory'
import { layout } from '../layout'
import { live } from '../live'
import { useLogs } from '../logs'
import { roomIcon } from '../rooms'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.entry))
const { plugins, entries, loaded, devicesOf, health } = useInventory()
const entry = computed(() => entries.value.find((e) => e.id === id.value))
const connections = computed(() => entry.value
  ? { name: 'integration', params: { id: entry.value.plugin }, query: { tab: 'connections' } }
  : { name: 'integrations' })
usePageTitle(() => entry.value?.title)
const state = computed(() => (entry.value ? health(entry.value) : 'idle'))
const rows = computed(() => deviceRows(devicesOf(id.value), live.entities.values(), layout.rooms))
const { logs } = useLogs(() => ({ entry: id.value, level: 'error', limit: 1 }))
const problem = computed(() => (state.value === 'bad' ? logs.value[0] : undefined))
const error = ref('')

const updatable = computed(() => {
  const p = plugins.value.find((x) => x.id === entry.value?.plugin)
  return !!p && p.id !== 'mcp' && p.online && p.enabled
})

</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="connections" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1 v-if="entry">
        <span :class="['mono', entry.plugin]" aria-hidden="true">{{ pluginTitle(entry.plugin).charAt(0) }}</span>{{ entry.title }}
      </h1>
    </header>
    <RouterLink v-if="problem && entry" class="errbox" role="alert" :to="{ name: 'logs', query: { plugin: entry.plugin } }">
      <Icon name="err" />{{ problem.message }}<span class="icon-btn" aria-hidden="true"><Icon name="log" /></span>
    </RouterLink>
    <section v-if="rows.length" class="card">
      <div v-for="r in rows" :key="r.device.id" :class="['row', 'device-row', { off: !r.device.enabled }]">
        <RouterLink :to="{ name: 'device', params: { id: r.device.id } }">
          <span class="ico"><Icon :name="r.icon" /></span>
          <span class="name">{{ r.device.name }}<small class="where"><Icon v-if="r.room" :name="roomIcon(r.room)" />{{ r.room?.name ?? t('rooms.none') }}</small></span>
          <HealthText :health="deviceHealth(r.device)" />
        </RouterLink>
        <RouterLink class="edit-device" :to="{ name: 'device-edit', params: { id: r.device.id }, state: { fromDevice: true } }" :aria-label="t('device.edit', { name: r.device.name })">
          <Icon name="edit" />{{ t('common.edit') }}
        </RouterLink>
      </div>
    </section>
    <div v-else-if="loaded && entry" class="empty small" role="img" :aria-label="t('devices.empty')"><Icon name="cpu" /></div>
    <p class="error" role="alert">{{ error }}</p>
    <div v-if="entry" class="actions pair">
      <RemoveConnection :entry="entry.id" :title="entry.title" @removed="router.replace(connections)" @failed="error = $event" />
      <RouterLink v-if="updatable" class="btn secondary" :to="{ name: 'plugin-setup', params: { id: entry.plugin }, query: { entry: entry.id } }">
        <Icon name="key" />{{ t('devices.update') }}
      </RouterLink>
    </div>
  </main>
</template>
