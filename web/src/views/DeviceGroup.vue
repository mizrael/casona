<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import StatusDot from '../components/StatusDot.vue'
import { useInventory } from '../inventory'
import { entityIcon, isOn } from '../kinds'
import { live } from '../live'
import { useLogs } from '../logs'
import { roomIcon } from '../rooms'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.entry))
const { entries, loaded, devicesOf, health } = useInventory()
const entry = computed(() => entries.value.find((e) => e.id === id.value))
const state = computed(() => (entry.value ? health(entry.value) : 'idle'))
const rows = computed(() => {
  const devices = new Map(devicesOf(id.value).map((d) => [d.id, d]))
  return [...live.entities.values()]
    .filter((e) => devices.has(e.device))
    .map((e) => ({ entity: e, room: devices.get(e.device)?.room ?? null }))
})
const { logs } = useLogs(() => ({ entry: id.value, level: 'error', limit: 1 }))
const problem = computed(() => (state.value === 'bad' ? logs.value[0] : undefined))
const error = ref('')

async function remove() {
  const { response, error: e } = await api.DELETE('/entries/{id}', { params: { path: { id: id.value } } })
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  await router.push({ name: 'devices' })
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'devices' }" aria-label="Back"><Icon name="back" /></RouterLink>
      <h1 v-if="entry">
        <span :class="['mono', entry.plugin]" aria-hidden="true">{{ entry.plugin.charAt(0).toUpperCase() }}</span>{{ entry.title }}
      </h1>
    </header>
    <RouterLink v-if="problem && entry" class="errbox" role="alert" :to="{ name: 'logs', query: { plugin: entry.plugin } }">
      <Icon name="err" />{{ problem.message }}<span class="icon-btn" aria-hidden="true"><Icon name="log" /></span>
    </RouterLink>
    <section v-if="rows.length" class="card">
      <RouterLink v-for="r in rows" :key="r.entity.id" class="row" :to="{ name: 'entity', params: { id: r.entity.id } }">
        <span :class="['ico', { on: isOn(r.entity) }]"><Icon :name="entityIcon(r.entity)" /></span>
        <span class="name">{{ r.entity.name }}<small v-if="r.room" class="where"><Icon :name="roomIcon(r.room)" />{{ r.room }}</small></span>
        <StatusDot :health="r.entity.available ? 'ok' : 'bad'" />
      </RouterLink>
    </section>
    <div v-else-if="loaded && entry" class="empty small" role="img" aria-label="No devices"><Icon name="cpu" /></div>
    <p class="error" role="alert">{{ error }}</p>
    <div v-if="entry" class="center remove">
      <ConfirmButton big label="Remove" :confirm="`Remove ${entry.title}`" @confirm="remove" />
    </div>
  </main>
</template>
