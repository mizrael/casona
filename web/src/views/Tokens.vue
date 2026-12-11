<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type Token } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'

const tokens = ref<Token[]>([])
const loaded = ref(false)

async function load() {
  const { data } = await api.GET('/tokens')
  tokens.value = data ?? []
  loaded.value = true
}

onMounted(load)

async function revoke(id: number) {
  await api.DELETE('/tokens/{id}', { params: { path: { id } } })
  await load()
}

const day = (t: number) => new Date(t).toLocaleDateString([], { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <div v-if="loaded && tokens.length === 0" class="empty" role="img" aria-label="No tokens"><Icon name="key" /></div>
    <section v-else-if="loaded" class="card">
      <div v-for="t in tokens" :key="t.id" class="row">
        <span class="ico"><Icon name="key" /></span>
        <span class="name">{{ t.name }}<small>{{ day(t.created_at) }}</small></span>
        <ConfirmButton :label="`Revoke ${t.name}`" confirm="Revoke" @confirm="revoke(t.id)" />
      </div>
    </section>
    <RouterLink class="btn fab" :to="{ name: 'token-new' }" aria-label="New token"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
