<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import Icon from './Icon.vue'
import { HOME, layout } from '../layout'
import { live } from '../live'
import { isAdmin } from '../session'
import type { IconName } from '../icons'

const route = useRoute()
const ALL: { to: string; icon: IconName; label: string; match: RegExp }[] = [
  { to: '/', icon: 'layout', label: 'Dashboards', match: /^\/($|dashboards|device\/)/ },
  { to: '/devices', icon: 'devices', label: 'Devices', match: /^\/devices/ },
  { to: '/automations', icon: 'zap', label: 'Automations', match: /^\/automations/ },
  { to: '/integrations', icon: 'plug', label: 'Integrations', match: /^\/integrations/ },
  { to: '/settings', icon: 'sliders', label: 'Settings', match: /^\/settings/ },
]
const tabs = computed(() => (isAdmin() ? ALL : ALL.slice(0, 1)))
const currentDashboard = computed(() => {
  if (route.name === 'home') return HOME
  return route.name === 'dashboard' ? Number(route.params.id) : null
})
</script>

<template>
  <nav :class="['tabs', { solo: !isAdmin() }]" aria-label="Main">
    <span class="brand" aria-hidden="true"><Icon name="house" size="lg" /></span>
    <template v-for="t in tabs" :key="t.to">
      <RouterLink
        :to="t.to"
        :aria-current="t.match.test(route.path) ? 'page' : undefined"
        :aria-label="t.to === '/integrations' && live.found ? `${t.label}, ${live.found} found` : undefined"
      >
        <span class="tab-ico"><Icon :name="t.icon" /><b v-if="t.to === '/integrations' && live.found" class="badge" aria-hidden="true">{{ live.found }}</b></span>{{ t.label }}
      </RouterLink>
      <span v-if="t.to === '/' && layout.dashboards.length" class="sub">
        <RouterLink
          v-for="d in layout.dashboards"
          :key="d.id"
          :to="d.id === HOME ? '/' : `/dashboards/${d.id}`"
          :aria-current="d.id === currentDashboard ? 'true' : undefined"
        >
          {{ d.name }}
        </RouterLink>
      </span>
    </template>
  </nav>
</template>
