<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { api, type FoundItem } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import { FOUND_SHOWN, foundIcon } from '../found'
import { t } from '../i18n'
import { live } from '../live'

const found = ref<FoundItem[]>([])
const loaded = ref(false)
const shown = computed(() => found.value.slice(0, FOUND_SHOWN))

async function load() {
  const { data } = await api.GET('/found')
  found.value = data ?? []
  loaded.value = true
}

onMounted(load)
watch(() => live.foundRevision, load)

async function ignore(id: number) {
  found.value = found.value.filter((f) => f.id !== id)
  await api.POST('/found/{id}/ignore', { params: { path: { id } } })
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1><Icon name="wifi" /><span class="sr">{{ t('title.found') }}</span></h1>
    </header>
    <div v-if="loaded && shown.length === 0" class="empty" role="img" :aria-label="t('found.empty')"><Icon name="wifi" /></div>
    <div class="grid">
      <section v-for="f in shown" :key="f.id" class="card found">
        <div class="row">
          <RouterLink :to="{ name: 'plugin-setup', params: { id: f.plugin }, query: { found: f.id } }" :aria-label="t('found.add', { name: f.name })">
            <span class="ico"><Icon :name="foundIcon(f.plugin)" /></span>
            <span class="name">{{ f.name }}<small>{{ f.address }}</small></span>
            <span class="pill add" aria-hidden="true"><Icon name="plus" /></span>
          </RouterLink>
          <ConfirmButton :label="t('found.ignoreName', { name: f.name })" :title="t('confirm.ignore', { name: f.name })" :confirm="t('found.ignore')" icon="eyeoff" @confirm="ignore(f.id)"><p>{{ t('confirm.found') }}</p></ConfirmButton>
        </div>
      </section>
    </div>
  </main>
</template>
