<script setup lang="ts">
import { computed, watch } from 'vue'
import { useRoute } from 'vue-router'
import TabBar from './components/TabBar.vue'
import { loadLayout, resetLayout } from './layout'
import { live } from './live'
import { isAdmin, me } from './session'

const route = useRoute()
const nav = computed(() => me.value !== null && !route.meta.public)

watch(
  () => [live.connected, live.layoutRevision] as const,
  ([connected]) => {
    if (connected) void loadLayout()
  },
)
watch(me, (user) => {
  if (!user) resetLayout()
})
</script>

<template>
  <TabBar v-if="nav" />
  <RouterView :class="{ bare: !nav, solo: nav && !isAdmin() }" />
</template>
