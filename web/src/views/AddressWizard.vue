<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type AddressFailure, type AddressJob } from '../api/client'
import { addressUrl, cleanName, inputError, ipError, lanIp, reachable, rebindLine, SUFFIX, type Field, type InputError } from '../address'
import Icon from '../components/Icon.vue'
import { t, type Key } from '../i18n'
import type { IconName } from '../icons'

type Mark = 'wait' | 'run' | 'ok' | 'bad'

const FAILURE: Record<AddressFailure, Key> = {
  token_refused: 'address.tokenRefused',
  duckdns_unavailable: 'address.unavailable',
  certificate_failed: 'address.certFailed',
  internal: 'common.error',
}
const STAGES = ['token', 'record', 'certificate', 'done'] as const
const STEPS: IconName[] = ['key', 'wifi', 'lock', 'globe']
const MARK_ICON: Record<Mark, IconName> = { wait: 'clock', run: 'auto', ok: 'check', bad: 'x' }
const MARK_LABEL: Record<Mark, Key> = { wait: 'address.waiting', run: 'address.running', ok: 'common.done', bad: 'address.failed' }

const route = useRoute()
const router = useRouter()
const leave = computed(() => {
  if (route.query.from === 'admin') return { name: 'first-device' }
  return { name: route.query.from === 'settings' ? 'system' : 'home' }
})
const step = ref(1)
const name = ref('')
const token = ref('')
const saved = ref('')
const pending = ref(false)
const ip = ref('')
const invalid = ref<'' | Field>('')
const error = ref('')
const busy = ref(false)
const job = ref<AddressJob | null>(null)
const nonce = ref('')
const reach = ref<Mark>('wait')
const copied = ref(false)
const lost = ref(false)
let misses = 0
let timer: ReturnType<typeof setInterval> | undefined
let gone = false

const host = computed(() => `${name.value}${SUFFIX}`)
const url = computed(() => addressUrl(name.value, location.port))
const keep = computed(() => !!saved.value && cleanName(name.value) === saved.value)
const failed = computed(() => !!job.value?.error || reach.value === 'bad' || lost.value)

function mark(i: number): Mark {
  const current = STAGES.indexOf(job.value?.stage ?? 'token')
  if (current > i) return 'ok'
  if (current < i) return 'wait'
  return job.value?.error ? 'bad' : 'run'
}

const checks = computed(() => [
  { icon: 'key' as const, text: t('address.tokenValid'), mark: mark(0) },
  { icon: 'wifi' as const, text: `${host.value} → ${ip.value}`, mark: mark(1) },
  { icon: 'lock' as const, text: t('address.certIssued'), mark: mark(2) },
  { icon: 'globe' as const, text: t('address.reachable'), mark: reach.value },
])

onMounted(async () => {
  const { data } = await api.GET('/address')
  if (gone) return
  if (!data) {
    ip.value ||= lanIp(location.hostname)
    return
  }
  if (route.query.from === 'restore' && data.name && data.expires && (await reachable(addressUrl(data.name, location.port), data.nonce))) {
    await router.replace(leave.value)
    return
  }
  name.value ||= data.name ?? ''
  saved.value = data.name ?? ''
  ip.value ||= data.ip || lanIp(data.lan_ip, location.hostname)
  if (route.query.verify !== '1' && data.name && !data.expires && !data.setup) {
    pending.value = true
    timer = setInterval(issued, 3000)
  } else if (route.query.verify === '1' && data.name) {
    job.value = data.setup ?? { name: data.name, stage: 'done', error: null }
    nonce.value = data.nonce
    step.value = 3
    await probe()
  }
})

onBeforeUnmount(() => {
  gone = true
  stop()
})

function stop() {
  clearInterval(timer)
  timer = undefined
}

async function fail(bad: InputError) {
  invalid.value = bad.field
  error.value = bad.message
  await nextTick()
  document.getElementById(bad.field)?.focus()
}

async function send<T>(request: () => Promise<T>): Promise<T | null> {
  busy.value = true
  try {
    return await request()
  } catch {
    error.value = t('common.noAnswer')
    return null
  } finally {
    busy.value = false
  }
}

function body() {
  return { name: name.value, token: keep.value ? undefined : token.value.trim() }
}

async function refused() {
  saved.value = ''
  await fail({ field: 'token', message: t(FAILURE.token_refused) })
}

function edit() {
  stop()
  pending.value = false
}

async function change() {
  saved.value = ''
  token.value = ''
  await nextTick()
  document.getElementById('token')?.focus()
}

async function issued() {
  const data = await api.GET('/address').then((r) => r.data, () => undefined)
  if (!timer || !data?.expires) return
  stop()
  location.replace(router.resolve({ name: 'address-setup', query: { ...route.query, verify: '1' } }).href)
}

async function check() {
  error.value = ''
  invalid.value = ''
  const bad = inputError(name.value, keep.value ? null : token.value)
  if (bad) return fail(bad)
  name.value = cleanName(name.value)
  const result = await send(() => api.POST('/address/check', { body: body() }))
  if (!result) return
  if (result.response.ok) {
    step.value = 2
  } else if (result.response.status === 422) {
    await refused()
  } else {
    error.value = errorText(result.error)
  }
}

async function start() {
  error.value = ''
  invalid.value = ''
  const bad = ipError(ip.value)
  if (bad) return fail(bad)
  const result = await send(() =>
    api.POST('/address/setup', { body: { ...body(), ip: ip.value.trim() } }),
  )
  if (!result) return
  if (!result.response.ok) {
    error.value = errorText(result.error)
    return
  }
  step.value = 3
  job.value = { name: name.value, stage: 'token', error: null }
  reach.value = 'wait'
  follow()
}

function follow() {
  stop()
  lost.value = false
  misses = 0
  error.value = ''
  timer = setInterval(poll, 1000)
}

async function poll() {
  const data = await api.GET('/address').then((r) => r.data, () => undefined)
  if (!timer) return
  if (!data?.setup) {
    if (++misses >= 10) {
      stop()
      lost.value = true
      error.value = t('common.noAnswer')
    }
    return
  }
  misses = 0
  job.value = data.setup
  nonce.value = data.nonce
  if (data.setup.error) {
    stop()
    if (data.setup.error === 'token_refused') {
      step.value = 1
      saved.value = ''
      invalid.value = 'token'
    }
    error.value = t(FAILURE[data.setup.error])
  } else if (data.setup.stage === 'done') {
    stop()
    location.replace(router.resolve({ name: 'address-setup', query: { ...route.query, verify: '1' } }).href)
  }
}

async function probe() {
  error.value = ''
  reach.value = 'run'
  if (await reachable(url.value, nonce.value)) {
    reach.value = 'ok'
    step.value = 4
  } else {
    reach.value = 'bad'
    error.value = t('address.unreachable', { host: host.value })
  }
}

function retry() {
  if (lost.value) follow()
  else if (reach.value === 'bad') probe()
  else start()
}

function back() {
  error.value = ''
  invalid.value = ''
  step.value = 1
}

async function copy() {
  await navigator.clipboard.writeText(rebindLine(name.value))
  copied.value = true
  setTimeout(() => (copied.value = false), 1500)
}

function open() {
  location.assign(route.query.from === 'admin' ? new URL(router.resolve(leave.value).href, url.value).href : url.value)
}
</script>

<template>
  <main class="app narrow">
    <header class="top"><h1><Icon name="globe" />{{ t('title.address') }}</h1></header>
    <nav v-if="!pending" class="steps" :aria-label="t('common.steps')">
      <span
        v-for="(icon, i) in STEPS"
        :key="i"
        :class="{ now: step === i + 1, done: step > i + 1, bad: step === i + 1 && !!error }"
        :aria-current="step === i + 1 ? 'step' : undefined"
      >
        <Icon :name="step > i + 1 ? 'check' : icon" />{{ i + 1 }}
      </span>
    </nav>
    <div v-if="error" class="errbox" role="alert">
      <Icon name="err" />{{ error }}
      <RouterLink v-if="step === 3" class="icon-btn" :to="{ name: 'logs', query: { plugin: 'core' } }" :aria-label="t('common.openLog')"><Icon name="log" /></RouterLink>
    </div>

    <template v-if="pending">
      <div class="done-mark off"><Icon name="lock" size="xl" /></div>
      <div class="addr-big">{{ host }}</div>
      <p class="pending" role="status"><span class="pill hot"><Icon name="auto" class="spin" />{{ t('address.pending') }}</span></p>
      <div class="actions">
        <RouterLink class="icon-btn" :to="{ name: 'logs', query: { plugin: 'core' } }" :aria-label="t('common.openLog')"><Icon name="log" /></RouterLink>
        <button class="btn secondary block" type="button" @click="edit"><Icon name="edit" />{{ t('address.change') }}</button>
      </div>
    </template>

    <form v-else-if="step === 1" novalidate @submit.prevent="check">
      <div class="field">
        <label for="name"><Icon name="globe" />{{ t('common.name') }}</label>
        <div class="suffix">
          <input id="name" v-model="name" autocomplete="off" autocapitalize="none" spellcheck="false" required :aria-invalid="invalid === 'name'" />
          <span>{{ SUFFIX }}</span>
        </div>
      </div>
      <div class="field">
        <label for="token"><Icon name="key" />{{ t('address.token') }}</label>
        <div v-if="keep" class="saved-token">
          <span class="dots" aria-hidden="true">••••••••</span>
          <span class="pill ok"><Icon name="check" />{{ t('address.saved') }}</span>
          <button id="token" type="button" @click="change"><Icon name="edit" />{{ t('address.change') }}</button>
        </div>
        <input v-else id="token" v-model="token" type="password" autocomplete="off" spellcheck="false" required :aria-invalid="invalid === 'token'" />
      </div>
      <div class="actions">
        <RouterLink class="btn secondary" :to="leave">{{ t('common.skip') }}</RouterLink>
        <button class="btn block" :disabled="busy" :aria-busy="busy">
          <template v-if="busy"><Icon name="auto" class="spin" />{{ t('common.working') }}</template>
          <template v-else>{{ t('common.next') }}<Icon name="next" /></template>
        </button>
      </div>
    </form>

    <form v-else-if="step === 2" novalidate @submit.prevent="start">
      <div class="field">
        <label for="ip"><Icon name="wifi" />{{ t('address.lanIp') }}</label>
        <input id="ip" v-model="ip" inputmode="decimal" autocomplete="off" required :aria-invalid="invalid === 'ip'" />
      </div>
      <div class="actions">
        <button class="btn secondary" type="button" :aria-label="t('common.back')" @click="back"><Icon name="back" /></button>
        <button class="btn block" :disabled="busy" :aria-busy="busy">
          <template v-if="busy"><Icon name="auto" class="spin" />{{ t('common.working') }}</template>
          <template v-else>{{ t('common.next') }}<Icon name="next" /></template>
        </button>
      </div>
    </form>

    <template v-else-if="step === 3">
      <section class="card">
        <ul class="events checks">
          <li v-for="c in checks" :key="c.icon">
            <span :class="['ico', c.mark]" role="img" :aria-label="t(MARK_LABEL[c.mark])"><Icon :name="MARK_ICON[c.mark]" /></span>
            <span class="muted"><Icon :name="c.icon" /></span>{{ c.text }}
          </li>
        </ul>
      </section>
      <section v-if="reach === 'bad'" class="card fix" :aria-label="t('address.fix')">
        <h3><Icon name="router" />{{ t('address.rebind') }}</h3>
        <div class="copy">
          <code>{{ rebindLine(name) }}</code>
          <button type="button" class="icon-btn" :aria-label="copied ? t('common.copied') : t('common.copy')" @click="copy"><Icon :name="copied ? 'check' : 'copy'" /></button>
        </div>
      </section>
      <div class="actions">
        <template v-if="failed">
          <RouterLink class="btn secondary" :to="leave">{{ t('common.skip') }}</RouterLink>
          <button class="btn block" type="button" :disabled="busy" @click="retry"><Icon name="auto" />{{ t('common.retry') }}</button>
        </template>
        <button v-else class="btn block" type="button" disabled aria-busy="true"><Icon name="auto" class="spin" />{{ t('common.working') }}</button>
      </div>
    </template>

    <template v-else>
      <div class="done-mark"><Icon name="lock" size="xl" /></div>
      <div class="addr-big">{{ url }}</div>
      <div class="actions"><button class="btn block" type="button" @click="open"><Icon name="ext" />{{ t('common.open') }}</button></div>
    </template>
  </main>
</template>
