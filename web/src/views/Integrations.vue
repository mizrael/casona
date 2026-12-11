<script setup lang="ts">
import Icon from '../components/Icon.vue'
import StatusDot from '../components/StatusDot.vue'
import { useInventory } from '../inventory'
import { pluginTitle } from '../integrations'
import { live } from '../live'

const { plugins, loaded, pluginHealth } = useInventory()
</script>

<template>
  <main class="app">
    <header class="top"><h1>Integrations</h1></header>
    <RouterLink v-if="live.found" class="card row found-card" :to="{ name: 'found' }" :aria-label="`${live.found} found`">
      <span class="ico"><Icon name="wifi" /></span>
      <span class="name"></span>
      <span class="count" aria-hidden="true">{{ live.found }}</span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
    <div v-if="loaded && plugins.length === 0" class="empty" role="img" aria-label="No integrations"><Icon name="plug" /></div>
    <div class="grid">
      <RouterLink v-for="p in plugins" :key="p.id" class="card row" :to="{ name: 'integration', params: { id: p.id } }">
        <span :class="['mono', p.id]" aria-hidden="true">{{ p.id.charAt(0).toUpperCase() }}</span>
        <span class="name">{{ pluginTitle(p.id) }}</span>
        <StatusDot :health="pluginHealth(p)" />
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
    </div>
  </main>
</template>
