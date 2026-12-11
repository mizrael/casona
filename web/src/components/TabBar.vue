<script setup lang="ts">
import { useRoute } from 'vue-router'
import Icon from './Icon.vue'
import { live } from '../live'
import type { IconName } from '../icons'

const route = useRoute()
const tabs: { to: string; icon: IconName; label: string; match: RegExp }[] = [
  { to: '/', icon: 'house', label: 'Home', match: /^\/(room|entity|device\/|$)/ },
  { to: '/devices', icon: 'cpu', label: 'Devices', match: /^\/devices/ },
  { to: '/automations', icon: 'zap', label: 'Automations', match: /^\/automations/ },
  { to: '/integrations', icon: 'plug', label: 'Integrations', match: /^\/integrations/ },
  { to: '/settings', icon: 'sliders', label: 'Settings', match: /^\/settings/ },
]
</script>

<template>
  <nav class="tabs" aria-label="Main">
    <span class="brand" aria-hidden="true"><Icon name="house" size="lg" /></span>
    <RouterLink
      v-for="t in tabs"
      :key="t.to"
      :to="t.to"
      :aria-current="t.match.test(route.path) ? 'page' : undefined"
      :aria-label="t.to === '/integrations' && live.found ? `${t.label}, ${live.found} found` : undefined"
    >
      <span class="tab-ico"><Icon :name="t.icon" /><b v-if="t.to === '/integrations' && live.found" class="badge" aria-hidden="true">{{ live.found }}</b></span>{{ t.label }}
    </RouterLink>
  </nav>
</template>
