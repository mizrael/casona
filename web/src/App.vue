<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import TabBar from './components/TabBar.vue'
import { isAdmin, me } from './session'

const route = useRoute()
const nav = computed(() => me.value !== null && isAdmin() && !route.meta.public)
</script>

<template>
  <TabBar v-if="nav" />
  <RouterView :class="{ bare: !nav }" />
</template>
