<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api, errorText } from '../api/client'
import { exportName, fileName, size, strength } from '../backup'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import type { IconName } from '../icons'

const back = useRoute().query.next === 'system' ? { name: 'system' } : { name: 'backup' }
const passphrase = ref('')
const repeat = ref('')
const busy = ref(false)
const error = ref('')
const file = ref<{ name: string; blob: Blob; url: string } | null>(null)
const level = computed(() => strength(passphrase.value))
const ready = computed(() => level.value >= 2 && passphrase.value === repeat.value)
const steps: IconName[] = ['lock', 'download']
const step = computed(() => (file.value ? 2 : 1))

async function create() {
  busy.value = true
  error.value = ''
  const { data, error: e, response } = await api.POST('/backup/export', {
    body: { passphrase: passphrase.value },
    parseAs: 'blob',
  })
  busy.value = false
  if (!data) {
    error.value = response.status === 429 ? t('backup.busy') : errorText(e)
    return
  }
  passphrase.value = ''
  repeat.value = ''
  const blob = data as Blob
  file.value = {
    name: fileName(response.headers.get('content-disposition'), exportName(Date.now())),
    blob,
    url: URL.createObjectURL(blob),
  }
}

onBeforeUnmount(() => {
  if (file.value) URL.revokeObjectURL(file.value.url)
})
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="back" :aria-label="t('common.close')"><Icon name="x" /></RouterLink>
      <h1><Icon name="download" />{{ t('title.export') }}</h1>
    </header>
    <nav class="steps" :aria-label="t('common.steps')">
      <span v-for="(icon, i) in steps" :key="i" :class="{ now: step === i + 1, done: step > i + 1 }" :aria-current="step === i + 1 ? 'step' : undefined">
        <Icon :name="step > i + 1 ? 'check' : icon" />{{ i + 1 }}
      </span>
    </nav>
    <form v-if="!file" @submit.prevent="create">
      <div class="field">
        <label for="p1"><Icon name="lock" />{{ t('backup.passphrase') }}</label>
        <input id="p1" v-model="passphrase" type="password" autocomplete="new-password" required />
      </div>
      <div :class="['strength', `s${level}`]" role="img" :aria-label="t('backup.strength', { level })"><span /><span /><span /><span /></div>
      <div class="field">
        <label for="p2"><Icon name="check" />{{ t('backup.passphrase') }}</label>
        <input id="p2" v-model="repeat" type="password" autocomplete="new-password" :aria-label="t('backup.repeat')" :aria-invalid="repeat && repeat !== passphrase ? 'true' : undefined" required />
      </div>
      <p class="note"><Icon name="warn" />{{ t('backup.warning') }}</p>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy || !ready">{{ t('common.next') }}<Icon name="next" /></button></div>
    </form>
    <template v-else>
      <div class="done-mark"><Icon name="check" size="xl" /></div>
      <section class="card row">
        <span class="ico on"><Icon name="file" /></span>
        <span class="name">{{ file.name }}<small>{{ size(file.blob.size) }}</small></span>
      </section>
      <div class="actions stack">
        <a class="btn block" :href="file.url" :download="file.name"><Icon name="download" />{{ t('backup.download') }}</a>
        <RouterLink v-if="back.name === 'system'" class="btn secondary block" :to="back">{{ t('update.update') }}</RouterLink>
      </div>
    </template>
  </main>
</template>
