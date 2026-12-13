<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'

const name = ref('')
const secret = ref('')
const created = ref('')
const error = ref('')
const busy = ref(false)
const copied = ref(false)

async function create() {
  busy.value = true
  const { data, error: e } = await api.POST('/tokens', { body: { name: name.value } })
  busy.value = false
  if (!data) {
    error.value = errorText(e)
    return
  }
  created.value = data.name
  secret.value = data.secret
}

async function copy() {
  try {
    await navigator.clipboard.writeText(secret.value)
    copied.value = true
  } catch {
    const node = document.getElementById('tok')
    if (!node) return
    const range = document.createRange()
    range.selectNodeContents(node)
    getSelection()?.removeAllRanges()
    getSelection()?.addRange(range)
  }
}

onBeforeUnmount(() => {
  secret.value = ''
})
</script>

<template>
  <main class="app narrow">
    <template v-if="secret">
      <header class="top"><h1>{{ created }}</h1></header>
      <div class="done-mark"><Icon name="key" size="xl" /></div>
      <div class="field">
        <label for="tok"><Icon name="eyeoff" />{{ t('tokens.shownOnce') }}</label>
        <div class="copy">
          <code id="tok">{{ secret }}</code>
          <button class="icon-btn" type="button" :aria-label="copied ? t('common.copied') : t('tokens.copy')" @click="copy">
            <Icon :name="copied ? 'check' : 'copy'" />
          </button>
        </div>
        <span class="sr" role="status">{{ copied ? t('common.copied') : '' }}</span>
      </div>
      <div class="actions"><RouterLink class="btn block" :to="{ name: 'tokens' }"><Icon name="check" />{{ t('common.done') }}</RouterLink></div>
    </template>
    <template v-else>
      <header class="top">
        <RouterLink class="icon-btn" :to="{ name: 'tokens' }" :aria-label="t('common.close')"><Icon name="x" /></RouterLink>
        <h1>{{ t('tokens.new') }}</h1>
      </header>
      <form @submit.prevent="create">
        <div class="field">
          <label for="n"><Icon name="key" />{{ t('common.name') }}</label>
          <input id="n" v-model="name" autocomplete="off" maxlength="64" required />
        </div>
        <p class="error" role="alert">{{ error }}</p>
        <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />{{ t('common.create') }}</button></div>
      </form>
    </template>
  </main>
</template>
