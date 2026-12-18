<script setup lang="ts">
import { computed, watch } from 'vue'
import { useRoute } from 'vue-router'
import InboxButton from './components/InboxButton.vue'
import TabBar from './components/TabBar.vue'
import { loadLayout, resetLayout } from './layout'
import { live } from './live'
import { notifications } from './notifications'
import { isAdmin, me } from './session'

const route = useRoute()
const nav = computed(() => me.value !== null && !route.meta.public)
const inbox = computed(() => nav.value && live.notices > 0 && route.name !== 'inbox')

watch(
  () => [live.connected, live.layoutRevision] as const,
  ([connected]) => {
    if (connected) void loadLayout()
  },
)
watch(me, (user, before) => {
  if (!user) resetLayout()
  if (user?.id !== before?.id) notifications.value = []
})
</script>

<template>
  <TabBar v-if="nav" />
  <InboxButton v-if="inbox" />
  <RouterView :class="{ bare: !nav, solo: nav && !isAdmin(), inbox }" />
</template>
