<script setup lang="ts">
import { onMounted } from 'vue'
import Icon from '../components/Icon.vue'
import StatusDot from '../components/StatusDot.vue'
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
      <RouterLink v-if="installed" class="icon-btn head-add" :to="{ name: 'integration-add' }" :aria-label="t('install.add')"><Icon name="plus" /></RouterLink>
    </header>
    <RouterLink v-if="live.found" class="card row found-card" :to="{ name: 'found' }" :aria-label="t(live.found === 1 ? 'found.one' : 'found.other', { n: live.found })">
      <span class="ico"><Icon name="wifi" /></span>
      <span class="name"></span>
      <span class="count" aria-hidden="true">{{ live.found }}</span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
    <div v-if="loaded && plugins.length === 0" class="empty" role="img" :aria-label="t('integrations.empty')"><Icon name="plug" /></div>
    <div class="grid">
      <RouterLink v-for="p in plugins" :key="p.id" :class="['card', 'row', { off: !p.enabled }]" :to="{ name: 'integration', params: { id: p.id } }">
        <span :class="['mono', p.id]" aria-hidden="true">{{ pluginTitle(p.id).charAt(0) }}</span>
        <span class="name">{{ pluginTitle(p.id) }}</span>
        <StatusDot :health="pluginHealth(p)" />
        <span class="chev"><Icon name="next" /></span>
      </RouterLink>
    </div>
    <RouterLink v-if="installed" class="btn fab mob" :to="{ name: 'integration-add' }" :aria-label="t('install.add')"><Icon name="plus" /></RouterLink>
  </main>
</template>
