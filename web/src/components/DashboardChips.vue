<script setup lang="ts">
import { t } from '../i18n'
import { HOME, MAX_DASHBOARDS, layout } from '../layout'
import { isAdmin } from '../session'
import Icon from './Icon.vue'

defineProps<{ current: number; adding?: boolean }>()
</script>

<template>
  <nav class="dchips" :aria-label="t('nav.dashboards')">
    <RouterLink
      v-for="d in layout.dashboards"
      :key="d.id"
      :to="d.id === HOME ? { name: 'home' } : { name: 'dashboard', params: { id: d.id } }"
      :aria-current="d.id === current ? 'page' : undefined"
    >
      {{ d.name }}
    </RouterLink>
    <RouterLink
      v-if="adding && isAdmin() && layout.dashboards.length < MAX_DASHBOARDS"
      class="new"
      :to="{ name: 'dashboard-new' }"
      :aria-label="t('title.newDashboard')"
    >
      <Icon name="plus" />
    </RouterLink>
  </nav>
</template>
