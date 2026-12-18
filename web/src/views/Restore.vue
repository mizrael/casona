<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api, errorText, type Schemas } from '../api/client'
import { TILES, WRONG_PASSPHRASE, base64, errorsIn, issueView, size, word } from '../backup'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import { locale, t } from '../i18n'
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
const report = ref<Schemas['Inspected'] | null>(null)
const steps: IconName[] = ['upload', 'list', 'check']
const step = computed(() => (report.value ? 3 : summary.value ? 2 : 1))
const shown = computed(() => report.value ?? summary.value)

const counts = computed(() => {
  const file = shown.value
  if (!file) return []
  return TILES.map((tile) => {
    const n = file.counts[tile.count]
    return { n, icon: tile.icon, label: t(word(n, tile.one, tile.many)), missing: errorsIn(file.issues, tile.sections) }
  })
})

const issues = computed(() => {
  const file = shown.value
  if (!file) return { warning: [], error: [] }
  const views = (level: 'warning' | 'error') => file.issues.filter((i) => i.level === level).map((i) => issueView(i, file))
  return { warning: views('warning'), error: views('error') }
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
    error.value = t('setup.wrongCode')
    bad.value = 'code'
  } else if (status === 429) {
    error.value = t('common.tooManyTries')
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
  const result = await send('/backup/restore')
  if (!result) return
  passphrase.value = ''
  if (!firstRun.value) setUser(null)
  report.value = result.data as Schemas['Inspected']
}

const day = (at: number) => new Date(at).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' })
</script>

<template>
  <main :class="['app', 'narrow', { login: firstRun }]">
    <header class="top">
      <RouterLink v-if="!report" class="icon-btn" :to="close" :aria-label="t('common.close')"><Icon name="x" /></RouterLink>
      <h1><Icon name="upload" />{{ t('title.restore') }}</h1>
    </header>
    <nav class="steps" :aria-label="t('common.steps')">
      <span v-for="(icon, i) in steps" :key="i" :class="{ now: step === i + 1, done: step > i + 1 }" :aria-current="step === i + 1 ? 'step' : undefined">
        <Icon :name="step > i + 1 && i < 2 ? 'check' : icon" />{{ i + 1 }}
      </span>
    </nav>
    <div v-if="error" class="errbox" role="alert">
      <Icon name="err" />{{ error }}
      <RouterLink v-if="bad === 'file' && !firstRun" class="icon-btn" :to="{ name: 'logs' }" :aria-label="t('common.openLog')"><Icon name="log" /></RouterLink>
    </div>
    <template v-if="step === 1">
      <label :class="['drop', { has: file, bad: bad === 'file' }]" for="f">
        <span :class="['ico', { on: file }]"><Icon name="file" /></span>
        <span v-if="file">{{ file.name }}<small>{{ size(file.size) }}</small></span>
        <span class="pill"><Icon name="upload" /><span class="sr">{{ t('restore.chooseFile') }}</span></span>
        <input id="f" type="file" class="sr" accept=".casona" :disabled="busy" @change="pick" />
      </label>
      <form @submit.prevent="inspect">
        <div v-if="firstRun" class="field">
          <label for="c"><Icon name="key" />{{ t('setup.code') }}</label>
          <input id="c" v-model="code" autocomplete="one-time-code" autocapitalize="characters" spellcheck="false" :aria-invalid="bad === 'code' ? 'true' : undefined" required />
        </div>
        <div class="field">
          <label for="p"><Icon name="lock" />{{ t('backup.passphrase') }}</label>
          <input id="p" v-model="passphrase" type="password" autocomplete="off" :aria-invalid="bad === 'passphrase' ? 'true' : undefined" required />
        </div>
        <div class="actions"><button class="btn block" :disabled="busy || !file">{{ t('common.next') }}<Icon name="next" /></button></div>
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
        <div v-if="summary.issues.length" class="chips">
          <span v-if="issues.warning.length" class="pill warn" role="img" :aria-label="`${issues.warning.length} ${t('restore.warnings')}`"><Icon name="warn" />{{ issues.warning.length }}</span>
          <span v-if="issues.error.length" class="pill err" role="img" :aria-label="`${issues.error.length} ${t('restore.errors')}`"><Icon name="err" />{{ issues.error.length }}</span>
        </div>
      </section>
      <div v-if="firstRun" class="actions">
        <button class="btn secondary" type="button" :aria-label="t('common.back')" @click="summary = null"><Icon name="back" /></button>
        <button class="btn block" type="button" :disabled="busy" @click="restore"><Icon name="upload" />{{ t('title.restore') }}</button>
      </div>
      <div v-else class="actions stack-reverse">
        <button class="btn secondary block" type="button" :aria-label="t('common.back')" @click="summary = null"><Icon name="back" /></button>
        <ConfirmButton class="edge" big icon="upload" :label="t('restore.replace')" :title="t('confirm.restore')" :confirm="t('restore.replace')" :disabled="busy" @confirm="restore"><p>{{ t('confirm.restoreEffect') }}</p></ConfirmButton>
      </div>
    </template>
    <template v-else-if="report">
      <section class="card report">
        <h2><Icon name="check" class="ok" />{{ t('restore.imported') }}</h2>
        <div class="counts">
          <div v-for="c in counts" :key="c.icon" role="img" :aria-label="`${c.n} ${c.label}`">
            <span v-if="c.missing" class="miss">−{{ c.missing }}</span><Icon :name="c.icon" />{{ c.n }}<small>{{ c.label }}</small>
          </div>
        </div>
      </section>
      <section v-for="level in (['warning', 'error'] as const)" v-show="issues[level].length" :key="level" class="card report">
        <h2>
          <Icon :name="level === 'warning' ? 'warn' : 'err'" :class="level" />{{ t(level === 'warning' ? 'restore.warnings' : 'restore.errors') }}
          <span :class="['pill', level === 'warning' ? 'warn' : 'err']">{{ issues[level].length }}</span>
        </h2>
        <ul class="issues">
          <li v-for="(issue, i) in issues[level]" :key="i" class="row">
            <span :class="['lvl', level]"><Icon :name="issue.icon" /></span>
            <span class="name"><b v-if="issue.mono" class="mono-key">{{ issue.title }}</b><template v-else>{{ issue.title }}</template><small>{{ issue.detail }}</small></span>
          </li>
        </ul>
      </section>
      <p v-if="report.more" class="report-more"><span class="pill err">+{{ report.more }}</span></p>
      <div class="actions"><RouterLink class="btn block" :to="next"><Icon name="next" />{{ t('common.done') }}</RouterLink></div>
    </template>
  </main>
</template>
