<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from '../api/client'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'

const last = ref<number | null>(null)

onMounted(async () => {
  const { data } = await api.GET('/backup')
  last.value = data?.last_export?.at ?? null
})

const day = (t: number) => new Date(t).toLocaleDateString([], { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <RouterLink class="card row" :to="{ name: 'backup' }">
      <span class="ico"><Icon name="download" /></span>
      <span class="name">Backup<small v-if="last">{{ day(last) }}</small></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
  </main>
</template>
