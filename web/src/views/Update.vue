<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import Toggle from '../components/Toggle.vue'
import { locale, t } from '../i18n'
import { STEPS, needsBackup, notesUrl, reason, retryable, running, step, type UpdateStatus } from '../update'

const router = useRouter()
const status = ref<UpdateStatus>()
const lastExport = ref<number | null>(null)
const unavailable = ref(false)
const askBackup = ref(false)
const checking = ref(false)
const busy = ref(false)
const error = ref('')
let timer: ReturnType<typeof setTimeout> | undefined
let gone = false
const MARK_ICON = { wait: 'circle', run: 'auto', ok: 'check', bad: 'x' } as const

async function load() {
  const { data, response } = await api.GET('/update')
  if (data) status.value = data
  unavailable.value = !data && response.status === 503
  if (status.value && running(status.value)) schedule()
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
    if (data) status.value = data
  } finally {
    checking.value = false
  }
}

async function start() {
  if (!askBackup.value && needsBackup(lastExport.value, Date.now())) {
    askBackup.value = true
    return
  }
  const version = status.value?.latest
  if (!version) return
  askBackup.value = false
  busy.value = true
  error.value = ''
  try {
    const { data, error: e } = await api.POST('/update', { body: { version } })
    if (data) status.value = data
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

const run = computed(() => status.value?.run ?? null)
const current = computed(() => status.value?.current ?? '')
const updated = computed(() => run.value?.result === 'updated')
const failed = computed(() => !!run.value?.result && !updated.value)
const checkedAt = computed(() =>
  status.value?.checked ? new Date(status.value.checked).toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit' }) : '',
)
const exportedAt = computed(() =>
  lastExport.value ? new Date(lastExport.value).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' }) : t('update.never'),
)
const marks = computed(() => {
  const r = run.value
  if (!r) return []
  const at = step(r)
  return STEPS.map((s, i) => ({ ...s, mark: i < at ? 'ok' : i === at ? (r.stage === 'rollback' ? 'bad' : 'run') : 'wait' } as const))
})

function done() {
  if (updated.value) location.assign(router.resolve({ name: 'system' }).href)
  else void router.push({ name: 'system' })
}

onMounted(() => {
  void load()
  void api.GET('/backup').then(({ data }) => (lastExport.value = data?.last_export?.at ?? null))
})
onBeforeUnmount(() => {
  gone = true
  clearTimeout(timer)
})
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="askBackup ? { name: 'update' } : { name: 'system' }" :aria-label="t('common.back')" @click="askBackup = false"><Icon name="back" /></RouterLink>
      <h1>{{ t('title.update') }}</h1>
    </header>
    <p v-if="unavailable" class="error" role="alert">{{ t('common.error') }}</p>
    <template v-else-if="status">
      <section v-if="askBackup" class="card update-hero">
        <span class="big on"><Icon name="box" size="xl" /></span>
        <div class="vers">{{ t('title.backup') }}</div>
        <div class="pills"><span :class="['pill', 'bad']"><Icon name="clock" />{{ exportedAt }}</span></div>
        <div class="actions stack">
          <RouterLink class="btn block" :to="{ name: 'backup-export', query: { next: 'update' } }"><Icon name="download" />{{ t('update.backUp') }}</RouterLink>
          <button class="btn secondary block" type="button" @click="start">{{ t('update.update') }}</button>
        </div>
      </section>
      <template v-else-if="run && !run.result">
        <section class="card update-hero">
          <span class="big on"><Icon name="download" size="xl" /></span>
          <div class="vers"><span class="old">{{ run.from }}</span><Icon name="arrow" /><span>{{ run.to }}</span></div>
        </section>
        <section class="card update-steps">
          <ul class="events checks" role="status">
            <li v-for="s in marks" :key="s.key">
              <span :class="['ico', s.mark]"><Icon :name="MARK_ICON[s.mark]" /></span>
              <span class="muted"><Icon :name="s.icon" /></span>
              <span class="grow">{{ t(s.key) }}<span v-if="s.key === 'update.download' && s.mark === 'run' && run.percent !== null" class="stage-bar"><i :style="{ width: `${run.percent}%` }"></i></span></span>
              <span v-if="s.key === 'update.download' && s.mark === 'run' && run.percent !== null" class="pct">{{ run.percent }}%</span>
            </li>
          </ul>
        </section>
      </template>
      <section v-else-if="updated" class="card update-hero">
        <span class="big ok"><Icon name="check" size="xl" /></span>
        <div class="vers">{{ run?.to }}</div>
        <div class="pills"><span class="pill ok"><Icon name="check" />{{ t('update.updated') }}</span></div>
        <div class="actions"><button class="btn" type="button" @click="done">{{ t('common.done') }}</button></div>
      </section>
      <section v-else-if="failed && run" class="card update-hero">
        <span class="big bad"><Icon name="warn" size="xl" /></span>
        <div class="vers">{{ current }}</div>
        <div class="pills">
          <span class="pill bad"><Icon name="x" />{{ run.to }} · {{ t('update.failed') }}</span>
          <span class="pill"><Icon :name="reason(run.code).icon" />{{ t(reason(run.code).key) }}</span>
        </div>
        <div class="actions">
          <button v-if="status.latest && retryable(run.code)" class="btn" type="button" :disabled="busy" @click="start"><Icon name="auto" />{{ t('common.retry') }}</button>
          <button v-else class="btn secondary" type="button" @click="done">{{ t('common.done') }}</button>
        </div>
      </section>
      <section v-else-if="status.latest" class="card update-hero">
        <span class="big on"><Icon name="download" size="xl" /></span>
        <div class="vers"><span class="old">{{ current }}</span><Icon name="arrow" /><span>{{ status.latest }}</span></div>
        <div class="actions">
          <button v-if="status.supported" class="btn" type="button" :disabled="busy" @click="start"><Icon :name="busy ? 'auto' : 'download'" :class="{ spin: busy }" />{{ t('update.update') }}</button>
          <a class="icon-btn" :href="notesUrl(status.latest)" target="_blank" rel="noopener noreferrer" :aria-label="t('update.notes')" :title="t('update.notes')"><Icon name="ext" /></a>
        </div>
      </section>
      <section v-else class="card update-hero">
        <span class="big ok"><Icon name="check" size="xl" /></span>
        <div class="vers">{{ current }}</div>
        <div class="pills">
          <span class="pill ok"><Icon name="check" />{{ t('update.latest') }}</span>
          <span v-if="checkedAt" :class="['stamp', { bad: status.check_failed }]"><Icon name="clock" />{{ checkedAt }}</span>
        </div>
        <div class="actions">
          <button class="btn secondary" type="button" :disabled="checking" @click="check"><Icon name="search" :class="{ spin: checking }" />{{ t('update.check') }}</button>
        </div>
      </section>
      <p class="error" role="alert">{{ error }}</p>
      <div v-if="status.supported && !askBackup && !(run && !run.result)" class="card row update-auto">
        <span :class="['ico', { on: status.auto }]"><Icon name="auto" /></span>
        <span class="name">{{ t('update.auto') }}</span>
        <Toggle :on="status.auto" :label="t('update.auto')" @toggle="toggleAuto" />
      </div>
    </template>
  </main>
</template>

<style scoped>
.update-hero { text-align: center; padding: 28px 18px 24px; }
.big { display: grid; place-items: center; width: 88px; height: 88px; border-radius: 28px; margin: 0 auto 14px; background: var(--bg); color: var(--muted); }
.big.on { background: var(--accent-soft); color: var(--accent); }
.big.ok { background: var(--ok-soft); color: var(--ok); }
.big.bad { background: #f6d9d5; color: #a3251a; }
.vers { display: flex; justify-content: center; align-items: center; gap: 12px; font-size: 30px; font-weight: 800; letter-spacing: -0.02em; font-variant-numeric: tabular-nums; }
.vers .old, .vers .i { color: var(--muted); }
.pills { display: flex; justify-content: center; gap: 8px; margin-top: 12px; flex-wrap: wrap; }
.pill .i, .stamp .i { width: 16px; height: 16px; }
.pill.bad { background: #f6d9d5; color: #a3251a; }
.stamp { display: inline-flex; align-items: center; gap: 6px; color: var(--muted); font-size: 14px; font-weight: 600; }
.stamp.bad { color: #a3251a; }
.actions { justify-content: center; align-items: center; margin-top: 24px; }
.actions.stack { max-width: 360px; margin-left: auto; margin-right: auto; }
.update-steps, .update-auto { margin-top: 12px; }
.checks .ico.wait { background: var(--bg); color: var(--line); }
.checks .ico.run { background: var(--accent-soft); color: var(--accent); }
.error:empty { display: none; }
</style>
