<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api } from '../api/client'
import DeviceTree from '../components/DeviceTree.vue'
import HealthText from '../components/HealthText.vue'
import Icon from '../components/Icon.vue'
import IntegrationHeader from '../components/IntegrationHeader.vue'
import LogList from '../components/LogList.vue'
import { deviceRows, deviceTree } from '../deviceTree'
import { t } from '../i18n'
import { installed, loadInstaller } from '../installer'
import { pluginTitle } from '../integrations'
import { useInventory } from '../inventory'
import { layout } from '../layout'
import { live } from '../live'
import { useLogs } from '../logs'
import { usePageTitle } from '../title'

const route = useRoute()
const id = computed(() => String(route.params.id))
usePageTitle(() => pluginTitle(id.value))
const { plugins, entries, devicesOf, health, pluginHealth } = useInventory()
const plugin = computed(() => plugins.value.find((p) => p.id === id.value))
const pluginEntries = computed(() => entries.value.filter((e) => e.plugin === id.value))
const tab = computed(() => (route.query.tab === 'connections' || route.query.tab === 'log' ? route.query.tab : 'devices'))
const tree = computed(() => {
  const devices = [...live.devices.values()].filter((d) => d.plugin === id.value)
  return deviceTree(deviceRows(devices, live.entities.values(), layout.rooms))
})
const { logs } = useLogs(() => ({ plugin: id.value, limit: 5 }))
const update = ref<string | null>(null)

onMounted(async () => {
  await loadInstaller()
  if (!installed.value?.has(id.value)) return
  const { data } = await api.GET('/plugins/{id}/update', { params: { path: { id: id.value } } })
  update.value = data?.flow ?? null
})
</script>

<template>
  <main class="app">
    <IntegrationHeader :id="id" :tab="tab" :logo="plugin?.logo" :health="plugin && pluginHealth(plugin)" :can-add="plugin?.online && plugin.enabled">
      <RouterLink v-if="update" class="btn secondary" :to="{ name: 'integration-install', params: { flow: update } }">{{ t('install.update') }}</RouterLink>
    </IntegrationHeader>
    <section v-if="tab === 'connections'" class="card list">
      <RouterLink v-for="e in pluginEntries" :key="e.id" :class="['row', { off: health(e) === 'off' }]" :to="{ name: 'device-group', params: { entry: e.id } }">
        <span class="name">{{ e.title }}<small>{{ t('integrations.deviceCount', { n: devicesOf(e.id).length }) }}</small></span>
        <HealthText :health="health(e)" />
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
      <p v-if="!pluginEntries.length" class="muted-line">{{ t('integrations.noConnections') }}</p>
    </section>
    <section v-else-if="tab === 'log'" class="card list" :aria-label="t('logs.log')">
      <LogList :logs="logs" />
      <RouterLink class="btn text" :to="{ name: 'logs', query: { plugin: id } }">{{ t('logs.all', { name: pluginTitle(id) }) }}</RouterLink>
    </section>
    <section v-else-if="tree.count" class="card list device-list"><DeviceTree :branches="tree.branches" details /></section>
    <p v-else-if="live.ready" class="muted-line">{{ t('integrations.noDevices') }}</p>
  </main>
</template>
