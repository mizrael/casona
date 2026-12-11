<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type PluginInfo } from '../api/client'
import Icon from '../components/Icon.vue'

const plugins = ref<PluginInfo[]>([])

onMounted(async () => {
  const { data } = await api.GET('/plugins')
  plugins.value = (data ?? []).filter((p) => p.online)
})

const title = (id: string) => id.charAt(0).toUpperCase() + id.slice(1)
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'plugins' }" aria-label="Close"><Icon name="x" /></RouterLink>
      <h1>Add</h1>
    </header>
    <RouterLink v-for="p in plugins" :key="p.id" class="choice" :to="{ name: 'plugin-setup', params: { id: p.id } }">
      <span class="mono" aria-hidden="true">{{ p.id.charAt(0).toUpperCase() }}</span><span>{{ title(p.id) }}</span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
  </main>
</template>
