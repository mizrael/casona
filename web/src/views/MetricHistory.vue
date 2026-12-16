<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { api, errorText, type Schemas } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { DAY_MS, localTime } from '../metricHistory'
import { formatMetric, MIB } from '../metrics'
import { isAdmin } from '../session'

const route = useRoute()
const storage = ref<Schemas['MetricStorage']>()
const occupied = computed(() => storage.value ? Math.max(0, storage.value.allocated_bytes - storage.value.reusable_bytes) : 0)
const error = ref('')
const busy = ref(false)
const dialog = ref<HTMLDialogElement>()
const pending = ref<number | 'purge'>()
const now = ref(Date.now())
const cutoff = computed(() => typeof pending.value === 'number' ? now.value - pending.value * DAY_MS : now.value)
const intervals = [
  ['storage.hour', '30 s'], ['storage.hours', '5 min'], ['storage.week', '30 min'], ['storage.month', '1 h'],
] as const
const daysLabel = (days: number) => days === 1 ? t('storage.day') : t('storage.days', { n: days })
const size = (bytes: number) => `${formatMetric(bytes / MIB, 1)} MiB`

watch(isAdmin, (admin) => {
  if (admin) void request('load')
  else {
    dialog.value?.close()
    storage.value = undefined
    error.value = ''
  }
}, { immediate: true })

async function select(choice: number | 'purge') {
  if (!storage.value || busy.value || choice === storage.value.days) return
  if (choice !== 'purge' && choice > storage.value.days) return request(choice)
  now.value = Date.now()
  pending.value = choice
  await nextTick()
  dialog.value?.showModal()
}

function confirm() {
  const choice = pending.value
  if (choice == null) return
  dialog.value?.close()
  void request(choice, true)
}

async function request(action: number | 'purge' | 'load', confirmed = false) {
  if (!isAdmin() || busy.value) return
  busy.value = true
  error.value = ''
  try {
    const signal = AbortSignal.timeout(15_000)
    const result = action === 'load'
      ? await api.GET('/system/metrics/storage', { signal })
      : action === 'purge'
        ? await api.POST('/system/metrics/purge', { body: { confirm: confirmed }, signal })
        : await api.PUT('/system/metrics/storage', { body: { days: action, confirm: confirmed }, signal })
    if (!isAdmin()) return
    if (result.data) storage.value = result.data
    else error.value = errorText(result.error)
  } catch {
    if (isAdmin()) error.value = t('common.noAnswer')
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <main class="app narrow" :aria-busy="busy">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'resources', query: route.query }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1>{{ t('title.metricHistory') }}</h1>
      <span class="pill">{{ t('users.admin') }}</span>
    </header>
    <div v-if="error" class="card">
      <p class="error" role="alert">{{ t('storage.error') }} · {{ error }}</p>
      <button class="btn secondary block" type="button" @click="request('load')">{{ t('common.retry') }}</button>
    </div>
    <p v-if="busy" class="center" role="status">{{ t('common.working') }}…</p>
    <template v-if="storage && !error">
      <section class="card">
        <h2><Icon name="chart" />{{ t('storage.title') }}</h2>
        <div class="space">
          <span :title="`${formatMetric(occupied)} B`">{{ t('storage.occupied') }}<b>{{ size(occupied) }}</b></span>
          <span :title="`${formatMetric(storage.reusable_bytes)} B`">{{ t('storage.free') }}<b>{{ size(storage.reusable_bytes) }}</b></span>
        </div>
        <div class="bar" aria-hidden="true">
          <span :style="{ width: `${storage.allocated_bytes ? 100 * occupied / storage.allocated_bytes : 0}%` }"></span>
        </div>
        <div class="totals">
          <span :title="`${formatMetric(storage.allocated_bytes)} B`">{{ t('storage.allocated') }}: {{ size(storage.allocated_bytes) }}</span>
          <span :title="`${formatMetric(storage.wal_bytes)} B`">WAL: {{ size(storage.wal_bytes) }}</span>
        </div>
        <p v-if="storage.oldest != null">{{ t('storage.oldest') }}: {{ localTime(storage.oldest) }}</p>
        <p>{{ t('storage.sqlite') }}</p>
      </section>
      <section class="card">
        <h2>{{ t('storage.retention') }}<small>{{ t('storage.default') }}</small></h2>
        <div class="seg small" role="group" :aria-label="t('storage.retention')">
          <button v-for="days in [1, 7, 30]" :key="days" type="button" :disabled="busy" :aria-pressed="storage.days === days" @click="select(days)">
            {{ daysLabel(days) }}
          </button>
        </div>
        <table>
          <thead><tr><th>{{ t('storage.age') }}</th><th>{{ t('storage.interval') }}</th></tr></thead>
          <tbody>
            <tr v-for="[age, step] in intervals" :key="age"><td>{{ t(age) }}</td><td>{{ step }}</td></tr>
          </tbody>
        </table>
        <p>{{ t('storage.expiry') }}</p>
      </section>
      <button class="btn danger edge block" type="button" aria-haspopup="dialog" :disabled="busy" @click="select('purge')">
        <Icon name="trash" />{{ t('storage.clear') }}
      </button>
      <dialog ref="dialog" class="card" aria-labelledby="confirm-title" @close="pending = undefined">
        <template v-if="pending != null">
          <h2 id="confirm-title">{{ pending === 'purge' ? t('storage.clearTitle') : t('storage.reduceTitle', { days: daysLabel(pending) }) }}</h2>
          <p v-if="pending === 'purge'">{{ t('storage.purge') }}</p>
          <template v-else>
            <b>{{ daysLabel(storage.days) }} → {{ daysLabel(pending) }}</b>
            <p>{{ t('storage.reduce', { cutoff: localTime(cutoff), days: daysLabel(pending) }) }}</p>
          </template>
          <p v-if="storage.oldest != null && storage.oldest < cutoff">{{ t('storage.affected') }}: {{ localTime(storage.oldest) }} – {{ localTime(cutoff) }}</p>
          <p v-else>{{ t('storage.none') }}</p>
          <p>{{ t('storage.unchanged') }}</p>
          <p>{{ t('storage.warning') }}</p>
          <button class="btn danger block" data-armed type="button" @click="confirm">
            {{ pending === 'purge' ? t('storage.clear') : t('storage.confirmReduce', { days: daysLabel(pending) }) }}
          </button>
          <button class="btn secondary block" type="button" autofocus @click="dialog?.close()">{{ t('common.cancel') }}</button>
        </template>
      </dialog>
    </template>
  </main>
</template>

<style scoped>
section { margin-bottom: 16px; }
h2 { flex-wrap: wrap; }
h2 small { margin-left: auto; font-size: 14px; color: var(--muted); }
p { line-height: 1.45; font-size: 15px; }
section p { color: var(--muted); margin-bottom: 0; }
.space, .totals { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 8px; font-size: 14px; font-weight: 600; color: var(--muted); }
.space { margin-top: 18px; }
.space b { display: block; font-size: 25px; color: var(--ink); margin-top: 5px; }
.bar { margin: 12px 0; height: 18px; }
.seg { background: var(--bg); box-shadow: none; margin: 14px 0; }
table { width: 100%; text-align: left; border-collapse: collapse; }
td, th { padding: 10px 0; border-bottom: 1px solid var(--line); }
th { font-size: 14px; color: var(--muted); }
td:last-child, th:last-child { text-align: right; }
dialog { color: var(--ink); width: min(480px, 94vw); border: 0; }
dialog::backdrop { background: #1f1b1677; }
.btn { margin-top: 12px; padding: 10px 16px; }
</style>
