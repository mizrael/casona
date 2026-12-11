<script setup lang="ts">
import { useRoute } from 'vue-router'
import Icon from './Icon.vue'
import type { IconName } from '../icons'

const route = useRoute()
const tabs: { to: string; icon: IconName; label: string; match: RegExp }[] = [
  { to: '/', icon: 'house', label: 'Home', match: /^\/(room|entity|device|$)/ },
  { to: '/automations', icon: 'zap', label: 'Automations', match: /^\/automations/ },
  { to: '/plugins', icon: 'plug', label: 'Plugins', match: /^\/plugins/ },
  { to: '/settings', icon: 'sliders', label: 'Settings', match: /^\/settings/ },
]
</script>

<template>
  <nav class="tabs" aria-label="Main">
    <span class="brand" aria-hidden="true"><Icon name="house" size="lg" /></span>
    <RouterLink v-for="t in tabs" :key="t.to" :to="t.to" :aria-current="t.match.test(route.path) ? 'page' : undefined">
      <Icon :name="t.icon" />{{ t.label }}
    </RouterLink>
  </nav>
</template>
