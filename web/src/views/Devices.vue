<script setup lang="ts">
import Icon from '../components/Icon.vue'
import StatusDot from '../components/StatusDot.vue'
import { groupIcon, pluginTitle } from '../integrations'
import { t } from '../i18n'
import { useInventory } from '../inventory'
import { live } from '../live'

const { entries, loaded, devicesOf, health } = useInventory()

function icon(entry: string) {
  const devices = new Set(devicesOf(entry).map((d) => d.id))
  return groupIcon([...live.entities.values()].filter((e) => devices.has(e.device)))
}
</script>

<template>
  <main class="app">
    <header class="top"><h1>{{ t('nav.devices') }}</h1></header>
    <div v-if="loaded && entries.length === 0" class="empty" role="img" :aria-label="t('devices.empty')"><Icon name="cpu" /></div>
    <div class="grid">
      <RouterLink v-for="e in entries" :key="e.id" class="card row" :to="{ name: 'device-group', params: { entry: e.id } }">
        <span :class="['mono', e.plugin]" aria-hidden="true">{{ e.plugin.charAt(0).toUpperCase() }}</span>
        <span class="name">{{ e.title }}<small>{{ pluginTitle(e.plugin) }}</small></span>
        <span class="pill"><Icon :name="icon(e.id)" />{{ devicesOf(e.id).length }}</span>
        <StatusDot :health="health(e)" />
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
    </div>
  </main>
</template>
