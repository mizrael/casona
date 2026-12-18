<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, type Token } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { locale, t } from '../i18n'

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

const day = (at: number) => new Date(at).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <div v-if="loaded && tokens.length === 0" class="empty" role="img" :aria-label="t('tokens.empty')"><Icon name="key" /></div>
    <section v-else-if="loaded" class="card">
      <div v-for="tok in tokens" :key="tok.id" class="row">
        <span class="ico"><Icon name="key" /></span>
        <span class="name">{{ tok.name }}<small>{{ day(tok.created_at) }}</small></span>
        <ConfirmButton :label="t('tokens.revokeName', { name: tok.name })" :title="t('confirm.revoke', { name: tok.name })" :confirm="t('tokens.revoke')" @confirm="revoke(tok.id)"><p>{{ t('confirm.token') }}</p></ConfirmButton>
      </div>
    </section>
    <RouterLink class="btn fab" :to="{ name: 'token-new' }" :aria-label="t('tokens.new')"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
