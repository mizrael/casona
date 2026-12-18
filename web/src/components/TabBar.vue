<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import Icon from './Icon.vue'
import { others } from '../layout'
import { attention } from '../installer'
import { live } from '../live'
import { t, type Key } from '../i18n'
import { isAdmin } from '../session'
import type { IconName } from '../icons'

const route = useRoute()
const ALL: { to: string; icon: IconName; label: Key; match: RegExp }[] = [
  { to: '/devices', icon: 'devices', label: 'nav.devices', match: /^\/devices/ },
  { to: '/automations', icon: 'zap', label: 'nav.automations', match: /^\/automations/ },
  { to: '/integrations', icon: 'plug', label: 'nav.integrations', match: /^\/integrations/ },
  { to: '/settings', icon: 'sliders', label: 'nav.settings', match: /^\/settings/ },
]
const tabs = computed(() => (isAdmin() ? ALL : []))
const notices = computed(() => live.found + attention.value)
const onDashboard = computed(() => /^\/($|dashboards|device\/)/.test(route.path))
const current = computed(() => (route.name === 'dashboard' || route.name === 'widget-new' ? Number(route.params.id) : null))
</script>

<template>
  <nav :class="['tabs', { solo: !isAdmin() }]" :aria-label="t('nav.main')">
    <span class="brand" aria-hidden="true"><Icon name="house" size="lg" /></span>
    <RouterLink class="mobile" to="/" :aria-current="onDashboard ? 'page' : undefined">
      <span class="tab-ico"><Icon name="layout" /></span>{{ t('nav.dashboards') }}
    </RouterLink>
    <RouterLink class="board" to="/" :aria-current="route.name === 'home' ? 'page' : undefined">
      <span class="tab-ico"><Icon name="house" /></span><span class="label">{{ t('title.home') }}</span>
    </RouterLink>
    <RouterLink
      v-for="d in others()"
      :key="d.id"
      class="board"
      :to="`/dashboards/${d.id}`"
      :title="d.name"
      :aria-current="d.id === current ? 'page' : undefined"
    >
      <span class="tab-ico"><Icon name="layout" /></span><span class="label">{{ d.name }}</span>
    </RouterLink>
    <span v-if="tabs.length" class="rule" aria-hidden="true"></span>
    <RouterLink
      v-for="tab in tabs"
      :key="tab.to"
      :to="tab.to"
      :aria-current="tab.match.test(route.path) ? 'page' : undefined"
      :aria-label="tab.to === '/integrations' && notices ? t('nav.found', { label: t(tab.label), n: notices }) : undefined"
    >
      <span class="tab-ico"><Icon :name="tab.icon" /><b v-if="tab.to === '/integrations' && notices" class="badge" aria-hidden="true">{{ notices }}</b></span>{{ t(tab.label) }}
    </RouterLink>
  </nav>
</template>
