<script setup lang="ts">
import { onMounted } from 'vue'
import Icon from '../components/Icon.vue'
import HealthText from '../components/HealthText.vue'
import PluginMark from '../components/PluginMark.vue'
import { t } from '../i18n'
import { useInventory } from '../inventory'
import { pluginTitle } from '../integrations'
import { installed, loadInstaller } from '../installer'
import { live } from '../live'

const { plugins, loaded, pluginHealth } = useInventory()
onMounted(loadInstaller)
</script>

<template>
  <main class="app">
    <header class="top">
      <h1>{{ t('nav.integrations') }}</h1>
      <RouterLink v-if="installed" class="btn secondary" :to="{ name: 'integration-add' }"><Icon name="plus" />{{ t('install.add') }}</RouterLink>
    </header>
    <RouterLink v-if="live.found" class="card row found-card" :to="{ name: 'found' }">
      <span class="ico"><Icon name="wifi" /></span>
      <span class="name">{{ t(live.found === 1 ? 'found.one' : 'found.other', { n: live.found }) }}</span>
      <span class="btn">{{ t('found.setUp') }}</span>
    </RouterLink>
    <div v-if="loaded && plugins.length === 0" class="empty state"><strong>{{ t('integrations.empty') }}</strong></div>
    <section v-else-if="plugins.length" class="card list grid-list">
      <RouterLink v-for="p in plugins" :key="p.id" :class="['row', { off: !p.enabled }]" :to="{ name: 'integration', params: { id: p.id } }">
        <PluginMark :id="p.id" :logo="p.logo" />
        <span class="name">{{ pluginTitle(p.id) }}</span>
        <HealthText :health="pluginHealth(p)" />
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
    </section>
  </main>
</template>
