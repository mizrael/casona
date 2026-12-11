<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { api, type Entry, type FoundItem, type PluginInfo } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import { FOUND_SHOWN, foundIcon } from '../found'
import { live } from '../live'

const plugins = ref<PluginInfo[]>([])
const entries = ref<Entry[]>([])
const found = ref<FoundItem[]>([])
const loaded = ref(false)
const addable = computed(() => plugins.value.some((p) => p.online))
const shown = computed(() => found.value.slice(0, FOUND_SHOWN))

async function loadFound() {
  const { data } = await api.GET('/found')
  found.value = data ?? []
}

async function load() {
  const [p, e] = await Promise.all([api.GET('/plugins'), api.GET('/entries'), loadFound()])
  plugins.value = p.data ?? []
  entries.value = e.data ?? []
  loaded.value = true
}

onMounted(load)
watch(() => live.foundRevision, loadFound)

async function ignore(id: number) {
  found.value = found.value.filter((f) => f.id !== id)
  await api.POST('/found/{id}/ignore', { params: { path: { id } } })
}

const entriesOf = (id: string) => entries.value.filter((e) => e.plugin === id)
const title = (id: string) => id.charAt(0).toUpperCase() + id.slice(1)

async function remove(id: string) {
  await api.DELETE('/entries/{id}', { params: { path: { id } } })
  await load()
}
</script>

<template>
  <main class="app">
    <header class="top"><h1>Plugins</h1></header>
    <template v-if="shown.length">
      <span class="section-ico" role="img" aria-label="Found"><Icon name="wifi" /></span>
      <div class="grid">
        <section v-for="f in shown" :key="f.id" class="card found">
          <div class="row">
            <RouterLink :to="{ name: 'plugin-setup', params: { id: f.plugin }, query: { found: f.id } }" :aria-label="`Add ${f.name}`">
              <span class="ico"><Icon :name="foundIcon(f.plugin)" /></span>
              <span class="name">{{ f.name }}<small>{{ f.address }}</small></span>
              <span class="pill add" aria-hidden="true"><Icon name="plus" /></span>
            </RouterLink>
            <ConfirmButton :label="`Ignore ${f.name}`" confirm="Ignore" icon="eyeoff" @confirm="ignore(f.id)" />
          </div>
        </section>
      </div>
      <span class="section-ico" role="img" aria-label="Installed"><Icon name="check" /></span>
    </template>
    <div v-if="loaded && plugins.length === 0" class="empty" role="img" aria-label="No plugins"><Icon name="plug" /></div>
    <div class="grid">
      <section v-for="p in plugins" :key="p.id" class="card">
        <div class="row">
          <span class="mono" aria-hidden="true">{{ p.id.charAt(0).toUpperCase() }}</span>
          <span class="name">{{ title(p.id) }}<small>{{ p.version ?? '' }}</small></span>
          <span :class="['pill', p.online ? 'ok' : '']" :aria-label="p.online ? 'Online' : 'Offline'" role="img">
            <Icon :name="p.online ? 'wifi' : 'x'" />
          </span>
        </div>
        <div v-for="e in entriesOf(p.id)" :key="e.id" class="row">
          <span class="ico"><Icon name="cpu" /></span>
          <span class="name">{{ e.title }}</span>
          <ConfirmButton :label="`Remove ${e.title}`" confirm="Remove" @confirm="remove(e.id)" />
        </div>
      </section>
    </div>
    <RouterLink v-if="addable" class="btn fab" :to="{ name: 'plugin-add' }" aria-label="Add"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
