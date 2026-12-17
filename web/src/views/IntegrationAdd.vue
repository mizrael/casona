<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import { api } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { installError } from '../installer'

const router = useRouter()
const url = ref('')
const busy = ref(false)
const error = ref('')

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
