<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { api, errorText } from '../api/client'
import { locale, t } from '../i18n'
import { STEPS, finished, marks, needsBackup, notesUrl, phase, reason, retryable, running, step, type UpdateStatus } from '../update'
import Icon from './Icon.vue'
import Toggle from './Toggle.vue'

const props = defineProps<{ version?: string; lastExport?: number | null }>()

const status = ref<UpdateStatus>()
const checking = ref(false)
const busy = ref(false)
const error = ref('')
const dialog = ref<HTMLDialogElement>()
let timer: ReturnType<typeof setTimeout> | undefined
let gone = false

function apply(next: UpdateStatus) {
  if (gone) return
  if (finished(status.value, next)) location.reload()
  status.value = next
  if (running(next)) schedule()
}

async function load() {
  const { data } = await api.GET('/update')
  if (data) apply(data)
  else if (status.value && running(status.value)) schedule()
}

function schedule() {
  if (gone) return
  clearTimeout(timer)
  timer = setTimeout(() => void load().catch(schedule), 2000)
}

async function check() {
  checking.value = true
  try {
    const { data } = await api.POST('/update/check')
    if (data) apply(data)
  } finally {
    checking.value = false
  }
}

function update() {
  if (needsBackup(props.lastExport, Date.now())) dialog.value?.showModal()
  else void start()
}

async function start() {
  dialog.value?.close()
  const version = status.value?.latest
  if (!version) return
  busy.value = true
  error.value = ''
  try {
    const { data, error: e } = await api.POST('/update', { body: { version } })
    if (data) apply(data)
    else error.value = errorText(e)
  } catch {
    error.value = t('common.error')
  } finally {
    busy.value = false
  }
  schedule()
}

async function toggleAuto() {
  if (!status.value) return
  const auto = !status.value.auto
  const { response } = await api.PUT('/update/auto', { body: { auto } })
  if (response.ok) status.value.auto = auto
}

function outside(e: MouseEvent) {
  if (e.target === dialog.value) dialog.value?.close()
}

const view = computed(() => (status.value ? phase(status.value) : null))
const run = computed(() => status.value?.run ?? null)
const current = computed(() => status.value?.current ?? props.version)
const at = computed(() => (run.value ? step(run.value) : 0))
const segments = computed(() => (run.value ? marks(run.value) : []))
const downloading = computed(() => run.value?.stage === 'download' && run.value.percent !== null)
const checkedAt = computed(() =>
  status.value?.checked ? new Date(status.value.checked).toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit' }) : '',
)
const exportedAt = computed(() =>
  props.lastExport ? new Date(props.lastExport).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' }) : t('update.never'),
)

onMounted(() => void load())
onBeforeUnmount(() => {
  gone = true
  clearTimeout(timer)
})
</script>

<template>
  <section v-if="current" class="card updates">
    <div v-if="view === 'running' && run" class="row">
      <span class="ico on"><Icon name="auto" class="spin" /></span>
      <span class="name">
        <span class="to">{{ run.from }}<Icon name="arrow" />{{ run.to }}</span>
        <small v-if="at < STEPS.length">{{ t(STEPS[at].key) }}<template v-if="downloading"> · {{ run.percent }}%</template></small>
      </span>
    </div>
    <div v-else class="row">
      <span :class="['ico', { ok: view === 'latest', on: view === 'available', bad: view === 'failed' }]">
        <Icon :name="view === 'failed' ? 'warn' : view === 'available' ? 'download' : view === 'latest' ? 'check' : 'box'" />
      </span>
      <span class="name">
        Casona {{ current }}
        <small v-if="view === 'failed' && run" class="to bad"><Icon name="x" />{{ run.to }} · {{ t(reason(run.code).key) }}</small>
        <small v-else-if="view === 'available'" class="to hot"><Icon name="arrow" />{{ status?.latest }}</small>
        <small v-else-if="view === 'latest'" :class="{ bad: status?.check_failed }">{{ t('update.latest') }}<template v-if="checkedAt"> · {{ checkedAt }}</template></small>
      </span>
      <a v-if="view === 'available' && status?.latest" class="icon-btn" :href="notesUrl(status.latest)" target="_blank" rel="noopener noreferrer" :aria-label="t('update.notes')" :title="t('update.notes')"><Icon name="ext" /></a>
      <button v-else-if="view === 'latest'" class="icon-btn" type="button" :disabled="checking" :aria-label="t('update.check')" :title="t('update.check')" @click="check"><Icon name="search" :class="{ spin: checking }" /></button>
    </div>
    <div v-if="view === 'running'" class="stages" role="progressbar" :aria-valuenow="at" aria-valuemin="0" :aria-valuemax="STEPS.length">
      <i v-for="(m, i) in segments" :key="i" :class="m"><b v-if="m === 'run' && downloading" :style="{ width: `${run?.percent}%` }"></b></i>
    </div>
    <div v-else-if="status?.supported && status.latest && (view === 'available' || retryable(run?.code))" class="actions">
      <button class="btn block" type="button" :disabled="busy" @click="update">
        <Icon :name="view === 'failed' ? 'auto' : 'download'" :class="{ spin: busy }" />{{ view === 'failed' ? t('common.retry') : t('update.updateTo', { version: status.latest }) }}
      </button>
    </div>
    <p class="error" role="alert">{{ error }}</p>
    <div v-if="status?.supported && view !== 'running'" class="row auto">
      <span :class="['ico', { on: status.auto }]"><Icon name="auto" /></span>
      <span class="name">{{ t('update.auto') }}</span>
      <Toggle :on="status.auto" :label="t('update.auto')" @toggle="toggleAuto" />
    </div>
    <dialog ref="dialog" class="confirm" aria-labelledby="update-backup" @click.stop="outside">
      <div>
        <h2 id="update-backup">{{ t('title.backup') }}</h2>
        <ul><li><Icon name="clock" /><span class="pill bad">{{ exportedAt }}</span></li></ul>
        <div class="actions pair">
          <button class="btn secondary" type="button" @click="start"><Icon name="download" />{{ t('update.update') }}</button>
          <RouterLink class="btn" :to="{ name: 'backup-export', query: { next: 'system' } }" autofocus><Icon name="box" />{{ t('update.backUp') }}</RouterLink>
        </div>
      </div>
    </dialog>
  </section>
</template>

<style scoped>
.updates { margin-top: 12px; }
.updates > .row:first-child { padding-top: 0; }
.updates .row > a.icon-btn { flex: none; min-height: 0; }
.updates .actions { margin: 4px 0 10px; }
.updates .auto { border-top: 1px solid var(--line); border-radius: 0; margin-top: 8px; padding-bottom: 0; min-height: 56px; }
.ico.ok { background: var(--ok-soft); color: var(--ok); }
.ico.bad { background: #f6d9d5; color: #a3251a; }
.to { display: flex; align-items: center; gap: 6px; }
.to .i { width: 16px; height: 16px; color: var(--muted); }
small.hot, small.hot .i { color: var(--accent-ink); font-weight: 700; }
small.bad, small.bad .i { color: #a3251a; font-weight: 700; }
.stages { display: grid; grid-template-columns: repeat(5, 1fr); gap: 6px; padding: 4px 6px 0; }
.stages i { height: 8px; border-radius: 99px; background: var(--line); overflow: hidden; }
.stages i.ok { background: var(--accent); }
.stages i.run { background: var(--accent-soft); }
.stages i.bad { background: #a3251a; }
.stages b { display: block; height: 100%; background: var(--accent); }
.pill.bad { background: #f6d9d5; color: #a3251a; }
.error:empty { display: none; }
</style>
