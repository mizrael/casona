<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { installError, loadInstaller, pollFlow, removed } from '../installer'
import { pluginTitle } from '../integrations'
import { useInventory } from '../inventory'

const router = useRouter()
const url = ref('')
const busy = ref(false)
const error = ref('')
const restoring = ref('')
let gone = false
const { load } = useInventory()

onMounted(loadInstaller)
onBeforeUnmount(() => {
  gone = true
})

async function reinstall(id: string) {
  restoring.value = id
  error.value = ''
  const { data, error: failed } = await api.POST('/plugins/{id}/reinstall', { params: { path: { id } } })
  const result = data ? await pollFlow(data.flow, () => gone) : null
  if (gone) return
  restoring.value = ''
  if (result?.status === 'done') {
    await Promise.all([load(), loadInstaller()])
    await router.replace({ name: 'integrations' })
  } else {
    error.value = installError(result?.status === 'failed' ? result.code : failed)
  }
}

async function next() {
  busy.value = true
  error.value = ''
  const { data, error: failed } = await api.POST('/plugins/install', { body: { url: url.value.trim() } })
  busy.value = false
  if (data) await router.push({ name: 'integration-install', params: { flow: data.flow } })
  else error.value = installError(failed)
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1>{{ t('install.add') }}</h1>
    </header>
    <div v-if="removed.length" class="multi">
      <button v-for="id in removed" :key="id" type="button" :disabled="!!restoring || busy" @click="reinstall(id)">
        <span :class="['mono', id]" aria-hidden="true">{{ pluginTitle(id).charAt(0) }}</span>
        <span class="name">{{ pluginTitle(id) }}</span>
        <Icon :name="restoring === id ? 'auto' : 'plus'" :class="{ spin: restoring === id }" />
      </button>
    </div>
    <form @submit.prevent="next">
      <div class="install-hero add-url"><Icon name="plug" size="xl" /></div>
      <div class="field">
        <label for="install-url"><Icon name="globe" />URL</label>
        <input id="install-url" v-model="url" type="url" inputmode="url" required autocomplete="off" spellcheck="false" placeholder="https://" />
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button class="btn block" type="submit" :disabled="busy || !url.trim()">
          <template v-if="busy"><Icon name="auto" class="spin" />{{ t('common.working') }}</template>
          <template v-else>{{ t('common.next') }}<Icon name="next" /></template>
        </button>
      </div>
    </form>
  </main>
</template>
