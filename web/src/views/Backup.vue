<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api } from '../api/client'
import { exportName } from '../backup'
import Icon from '../components/Icon.vue'

const last = ref<{ at: number; version: string } | null>(null)

onMounted(async () => {
  const { data } = await api.GET('/backup')
  last.value = data?.last_export ?? null
})

const day = (t: number) => new Date(t).toLocaleDateString([], { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'system' }" aria-label="Back"><Icon name="back" /></RouterLink>
      <h1><Icon name="download" />Backup</h1>
    </header>
    <section v-if="last" class="card row" aria-label="Last export">
      <span class="ico"><Icon name="file" /></span>
      <span class="name">{{ exportName(last.at) }}<small>{{ day(last.at) }} · v{{ last.version }}</small></span>
    </section>
    <div class="actions stack">
      <RouterLink class="btn block" :to="{ name: 'backup-export' }"><Icon name="download" />Export</RouterLink>
      <RouterLink class="btn secondary block" :to="{ name: 'backup-restore' }"><Icon name="upload" />Restore</RouterLink>
    </div>
  </main>
</template>
