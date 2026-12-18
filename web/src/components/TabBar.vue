<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import Icon from './Icon.vue'
import { HOME, layout } from '../layout'
import { attention } from '../installer'
import { live } from '../live'
import { t, type Key } from '../i18n'
import { isAdmin } from '../session'
import type { IconName } from '../icons'

const route = useRoute()
const ALL: { to: string; icon: IconName; label: Key; match: RegExp }[] = [
  { to: '/', icon: 'layout', label: 'nav.dashboards', match: /^\/($|dashboards|device\/)/ },
  { to: '/devices', icon: 'devices', label: 'nav.devices', match: /^\/devices/ },
  { to: '/automations', icon: 'zap', label: 'nav.automations', match: /^\/automations/ },
  { to: '/integrations', icon: 'plug', label: 'nav.integrations', match: /^\/integrations/ },
  { to: '/settings', icon: 'sliders', label: 'nav.settings', match: /^\/settings/ },
]
const tabs = computed(() => (isAdmin() ? ALL : ALL.slice(0, 1)))
const notices = computed(() => live.found + attention.value)
const currentDashboard = computed(() => {
  if (route.name === 'home') return HOME
  return route.name === 'dashboard' ? Number(route.params.id) : null
})
</script>

<template>
  <nav :class="['tabs', { solo: !isAdmin() }]" :aria-label="t('nav.main')">
    <span class="brand" aria-hidden="true"><Icon name="house" size="lg" /></span>
    <template v-for="tab in tabs" :key="tab.to">
      <RouterLink
        :to="tab.to"
        :aria-current="tab.match.test(route.path) ? 'page' : undefined"
        :aria-label="tab.to === '/integrations' && notices ? t('nav.found', { label: t(tab.label), n: notices }) : undefined"
      >
        <span class="tab-ico"><Icon :name="tab.icon" /><b v-if="tab.to === '/integrations' && notices" class="badge" aria-hidden="true">{{ notices }}</b></span>{{ t(tab.label) }}
      </RouterLink>
      <span v-if="tab.to === '/' && layout.dashboards.length" class="sub">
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
