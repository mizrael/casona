<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api } from '../api/client'
import DeviceTree from '../components/DeviceTree.vue'
import Icon from '../components/Icon.vue'
import LogList from '../components/LogList.vue'
import HealthText from '../components/HealthText.vue'
import Toggle from '../components/Toggle.vue'
import { deviceRows, deviceTree } from '../deviceTree'
import { t } from '../i18n'
import { builtIn, installed, loadInstaller } from '../installer'
import { groupIcon, pluginTitle } from '../integrations'
import { useInventory } from '../inventory'
import { layout } from '../layout'
import { live } from '../live'
import { useLogs } from '../logs'
import { usePageTitle } from '../title'

const route = useRoute()
const id = computed(() => String(route.params.id))
usePageTitle(() => pluginTitle(id.value))
const { plugins, entries, devicesOf, health, pluginHealth, load } = useInventory()
const plugin = computed(() => plugins.value.find((p) => p.id === id.value))
const pluginEntries = computed(() => entries.value.filter((e) => e.plugin === id.value))
const connections = computed(() => route.query.connections === '1')
const tree = computed(() => {
  const devices = [...live.devices.values()].filter((d) => d.plugin === id.value)
  return deviceTree(deviceRows(devices, live.entities.values(), layout.rooms))
})
const { logs } = useLogs(() => ({ plugin: id.value, limit: 5 }))
const busy = ref(false)

async function toggle() {
  if (!plugin.value) return
  busy.value = true
  await api.PATCH('/plugins/{id}', { params: { path: { id: id.value } }, body: { enabled: !plugin.value.enabled } })
  await load()
  busy.value = false
}

const removable = computed(() => (installed.value?.has(id.value) ?? false) || builtIn.value.has(id.value))
const update = ref<string | null>(null)

onMounted(async () => {
  await loadInstaller()
  if (!installed.value?.has(id.value)) return
  const { data } = await api.GET('/plugins/{id}/update', { params: { path: { id: id.value } } })
  update.value = data?.flow ?? null
})

function icon(entry: string) {
  const devices = new Set(devicesOf(entry).map((d) => d.id))
  return groupIcon([...live.entities.values()].filter((e) => devices.has(e.device)))
}
</script>

<template>
  <main class="app">
    <header class="top device-header">
      <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1>
        <span :class="['mono', id]" aria-hidden="true">{{ pluginTitle(id).charAt(0) }}</span>{{ pluginTitle(id) }}
        <HealthText v-if="plugin?.enabled" :health="pluginHealth(plugin)" />
      </h1>
      <div class="device-switch">
        <RouterLink v-if="update" class="pill upd" :to="{ name: 'integration-install', params: { flow: update } }"><Icon name="download" />{{ t('install.update') }}</RouterLink>
        <RouterLink class="icon-btn" :to="{ name: 'integration-info', params: { id } }" :aria-label="t('info.info')"><Icon name="info" /></RouterLink>
        <Toggle v-if="plugin" :on="plugin.enabled" :label="pluginTitle(id)" :disabled="busy" @toggle="toggle" />
      </div>
    </header>
    <div class="device">
      <div>
        <section v-if="pluginEntries.length || tree.count" class="card">
          <h3 class="log-head tree-head">
            <Icon :name="connections ? 'sliders' : 'devices'" />{{ t(connections ? 'integrations.connections' : 'nav.devices') }}
            <RouterLink class="tree-switch" :to="{ query: connections ? {} : { connections: '1' } }" replace>
              <Icon :name="connections ? 'devices' : 'sliders'" />{{ t(connections ? 'nav.devices' : 'integrations.connections') }}
            </RouterLink>
          </h3>
          <template v-if="connections">
            <RouterLink v-for="e in pluginEntries" :key="e.id" :class="['row', { off: health(e) === 'off' }]" :to="{ name: 'device-group', params: { entry: e.id } }">
              <span class="ico"><Icon name="user" /></span>
              <span class="name">{{ e.title }}</span>
              <span class="pill"><Icon :name="icon(e.id)" />{{ devicesOf(e.id).length }}</span>
              <HealthText :health="health(e)" />
              <span class="chev"><Icon name="next" /></span>
            </RouterLink>
          </template>
          <DeviceTree v-else-if="tree.count" :branches="tree.branches" />
          <div v-else-if="live.ready" class="empty small" role="img" :aria-label="t('devices.empty')"><Icon name="cpu" /></div>
        </section>
        <div class="actions stack">
          <RouterLink v-if="plugin?.online && plugin.enabled" class="btn block" :to="{ name: 'plugin-setup', params: { id } }"><Icon name="plus" />{{ t('common.add') }}</RouterLink>
          <RouterLink v-if="removable" class="btn danger block" :to="{ name: 'integration-uninstall', params: { id } }"><Icon name="trash" />{{ t('install.uninstall') }}</RouterLink>
        </div>
      </div>
      <section class="card" :aria-label="t('logs.log')">
        <h3 class="log-head">
          <Icon name="log" />{{ t('logs.log') }}
          <RouterLink class="icon-btn" :to="{ name: 'logs', query: { plugin: id } }" :aria-label="t('logs.all', { name: pluginTitle(id) })"><Icon name="ext" /></RouterLink>
        </h3>
        <LogList :logs="logs" />
      </section>
    </div>
  </main>
</template>
