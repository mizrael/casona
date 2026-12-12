<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api, errorText, type Schemas } from '../api/client'
import { WRONG_PASSPHRASE, base64, size, word } from '../backup'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import type { IconName } from '../icons'
import { setUser } from '../session'

const route = useRoute()
const firstRun = computed(() => route.name === 'first-restore')
const close = computed(() => (firstRun.value ? { name: 'first-run' } : { name: 'backup' }))
const next = computed(() => (firstRun.value ? { name: 'login', query: { next: '/settings/address/setup?from=restore' } } : { name: 'login' }))
const file = ref<File | null>(null)
const code = ref('')
const passphrase = ref('')
const busy = ref(false)
const error = ref('')
const bad = ref<'file' | 'passphrase' | 'code' | null>(null)
const summary = ref<Schemas['Inspected'] | null>(null)
const done = ref(false)
const steps: IconName[] = ['upload', 'list', 'check']
const step = computed(() => (done.value ? 3 : summary.value ? 2 : 1))

const counts = computed(() => {
  const c = summary.value?.counts
  if (!c) return []
  const item = (n: number, icon: IconName, one: string, many: string) => ({ n, icon, label: word(n, one, many) })
  return [
    item(c.users, 'users', 'user', 'users'),
    item(c.rooms, 'house', 'room', 'rooms'),
    item(c.dashboards, 'layout', 'dashboard', 'dashboards'),
    item(c.automations, 'zap', 'automation', 'automations'),
    item(c.accounts, 'plug', 'account', 'accounts'),
    item(c.tokens, 'key', 'API token', 'API tokens'),
  ]
})

function pick(event: Event) {
  summary.value = null
  file.value = (event.target as HTMLInputElement).files?.[0] ?? null
  error.value = ''
  bad.value = null
}

async function send(path: '/backup/inspect' | '/backup/restore') {
  if (!file.value) return null
  busy.value = true
  error.value = ''
  bad.value = null
  const result = await api.POST(path, {
    params: { header: firstRun.value ? { 'x-casona-setup-code': code.value } : {} },
    body: { file: await base64(file.value), passphrase: passphrase.value },
  })
  busy.value = false
  if (result.response.ok) return { data: result.data as unknown }
  const status = result.response.status
  const message = errorText(result.error)
  if (status === 403 && firstRun.value) {
    error.value = 'Wrong setup code'
    bad.value = 'code'
  } else if (status === 429) {
    error.value = 'Too many tries'
  } else {
    error.value = message
    bad.value = message === WRONG_PASSPHRASE ? 'passphrase' : status === 422 ? 'file' : null
  }
  summary.value = null
  return null
}

async function inspect() {
  const sent = file.value
  const result = await send('/backup/inspect')
  if (result && file.value === sent) summary.value = result.data as Schemas['Inspected']
}

async function restore() {
  if (!(await send('/backup/restore'))) return
  passphrase.value = ''
  if (!firstRun.value) setUser(null)
  done.value = true
}

const day = (t: number) => new Date(t).toLocaleDateString([], { day: 'numeric', month: 'short' })
</script>

<template>
  <main :class="['app', 'narrow', { login: firstRun }]">
    <header class="top">
      <RouterLink v-if="!done" class="icon-btn" :to="close" aria-label="Close"><Icon name="x" /></RouterLink>
      <h1><Icon name="upload" />Restore</h1>
    </header>
    <nav class="steps" aria-label="Steps">
      <span v-for="(icon, i) in steps" :key="i" :class="{ now: step === i + 1, done: step > i + 1 }" :aria-current="step === i + 1 ? 'step' : undefined">
        <Icon :name="step > i + 1 && i < 2 ? 'check' : icon" />{{ i + 1 }}
      </span>
    </nav>
    <div v-if="error" class="errbox" role="alert">
      <Icon name="err" />{{ error }}
      <RouterLink v-if="bad === 'file' && !firstRun" class="icon-btn" :to="{ name: 'logs' }" aria-label="Open log"><Icon name="log" /></RouterLink>
    </div>
    <template v-if="step === 1">
      <label :class="['drop', { has: file, bad: bad === 'file' }]" for="f">
        <span :class="['ico', { on: file }]"><Icon name="file" /></span>
        <span v-if="file">{{ file.name }}<small>{{ size(file.size) }}</small></span>
        <span class="pill"><Icon name="upload" /><span class="sr">Choose file</span></span>
        <input id="f" type="file" class="sr" accept=".casona" :disabled="busy" @change="pick" />
      </label>
      <form @submit.prevent="inspect">
        <div v-if="firstRun" class="field">
          <label for="c"><Icon name="key" />Setup code</label>
          <input id="c" v-model="code" autocomplete="one-time-code" autocapitalize="characters" spellcheck="false" :aria-invalid="bad === 'code' ? 'true' : undefined" required />
        </div>
        <div class="field">
          <label for="p"><Icon name="lock" />Passphrase</label>
          <input id="p" v-model="passphrase" type="password" autocomplete="off" :aria-invalid="bad === 'passphrase' ? 'true' : undefined" required />
        </div>
        <div class="actions"><button class="btn block" :disabled="busy || !file">Next<Icon name="next" /></button></div>
      </form>
    </template>
    <template v-else-if="step === 2 && summary">
      <section class="card">
        <div class="row">
          <span class="ico on"><Icon name="file" /></span>
          <span class="name">{{ file?.name }}<small>{{ day(summary.created) }} · v{{ summary.version }}</small></span>
        </div>
        <div class="counts">
          <div v-for="c in counts" :key="c.icon" role="img" :aria-label="`${c.n} ${c.label}`"><Icon :name="c.icon" />{{ c.n }}<small>{{ c.label }}</small></div>
        </div>
      </section>
      <div v-if="firstRun" class="actions">
        <button class="btn secondary" type="button" aria-label="Back" @click="summary = null"><Icon name="back" /></button>
        <button class="btn block" type="button" :disabled="busy" @click="restore"><Icon name="upload" />Restore</button>
      </div>
      <div v-else class="actions stack-reverse">
        <button class="btn secondary block" type="button" aria-label="Back" @click="summary = null"><Icon name="back" /></button>
        <ConfirmButton class="edge" big icon="upload" label="Replace everything" confirm="Replace everything with this backup" :disabled="busy" @confirm="restore" />
      </div>
    </template>
    <template v-else>
      <div class="done-mark"><Icon name="check" size="xl" /></div>
      <div class="actions"><RouterLink class="btn block" :to="next"><Icon name="next" />Next</RouterLink></div>
    </template>
  </main>
</template>
