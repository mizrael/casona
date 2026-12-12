<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type AddressFailure, type AddressJob } from '../api/client'
import { addressUrl, cleanName, lanIp, privateIp, reachable, rebindLine, SUFFIX, validName, validToken } from '../address'
import Icon from '../components/Icon.vue'
import type { IconName } from '../icons'

type Mark = 'wait' | 'run' | 'ok' | 'bad'

const FAILURE: Record<AddressFailure, string> = {
  token_refused: 'DuckDNS refused the token',
  duckdns_unavailable: 'DuckDNS unavailable',
  certificate_failed: 'Certificate failed',
  internal: 'Error',
}
const STAGES = ['token', 'record', 'certificate', 'done'] as const
const STEPS: IconName[] = ['key', 'wifi', 'lock', 'globe']
const MARK_ICON: Record<Mark, IconName> = { wait: 'clock', run: 'auto', ok: 'check', bad: 'x' }
const MARK_LABEL: Record<Mark, string> = { wait: 'Waiting', run: 'In progress', ok: 'Done', bad: 'Failed' }

const route = useRoute()
const router = useRouter()
const leave = computed(() => (route.query.from === 'settings' ? { name: 'system' } : { name: 'home' }))
const step = ref(1)
const name = ref('')
const token = ref('')
const ip = ref(lanIp(location.hostname))
const invalid = ref<'' | 'name' | 'token' | 'ip'>('')
const error = ref('')
const busy = ref(false)
const job = ref<AddressJob | null>(null)
const nonce = ref('')
const reach = ref<Mark>('wait')
const copied = ref(false)
let timer: ReturnType<typeof setInterval> | undefined

const host = computed(() => `${name.value}${SUFFIX}`)
const url = computed(() => addressUrl(name.value, location.port))
const failed = computed(() => !!job.value?.error || reach.value === 'bad')

function mark(i: number): Mark {
  const current = STAGES.indexOf(job.value?.stage ?? 'token')
  if (current > i) return 'ok'
  if (current < i) return 'wait'
  return job.value?.error ? 'bad' : 'run'
}

const checks = computed(() => [
  { icon: 'key' as const, text: 'Token valid', mark: mark(0) },
  { icon: 'wifi' as const, text: `${host.value} → ${ip.value}`, mark: mark(1) },
  { icon: 'lock' as const, text: 'Certificate issued', mark: mark(2) },
  { icon: 'globe' as const, text: 'Reachable from this browser', mark: reach.value },
])

onMounted(async () => {
  const { data } = await api.GET('/address')
  if (!data) return
  if (route.query.from === 'restore' && data.name && data.expires && (await reachable(addressUrl(data.name, location.port), data.nonce))) {
    await router.replace(leave.value)
    return
  }
  name.value ||= data.name ?? ''
  ip.value ||= data.ip ?? ''
  if (route.query.verify === '1' && data.name) {
    job.value = data.setup ?? { name: data.name, stage: 'done', error: null }
    nonce.value = data.nonce
    step.value = 3
    await probe()
  }
})

onBeforeUnmount(stop)

function stop() {
  clearInterval(timer)
  timer = undefined
}

async function check() {
  error.value = ''
  name.value = cleanName(name.value)
  invalid.value = !validName(name.value) ? 'name' : !validToken(token.value) ? 'token' : ''
  if (invalid.value) return
  busy.value = true
  const { error: e, response } = await api.POST('/address/check', { body: { name: name.value, token: token.value.trim() } })
  busy.value = false
  if (response.ok) {
    step.value = 2
  } else if (response.status === 422) {
    invalid.value = 'token'
    error.value = FAILURE.token_refused
  } else {
    error.value = response.status === 503 ? FAILURE.duckdns_unavailable : errorText(e)
  }
}

async function start() {
  error.value = ''
  invalid.value = privateIp(ip.value) ? '' : 'ip'
  if (invalid.value) return
  busy.value = true
  const { error: e, response } = await api.POST('/address/setup', {
    body: { name: name.value, token: token.value.trim(), ip: ip.value.trim() },
  })
  busy.value = false
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  step.value = 3
  job.value = { name: name.value, stage: 'token', error: null }
  reach.value = 'wait'
  stop()
  timer = setInterval(poll, 1000)
}

async function poll() {
  const { data } = await api.GET('/address')
  if (!data?.setup || !timer) return
  job.value = data.setup
  nonce.value = data.nonce
  if (data.setup.error) {
    stop()
    if (data.setup.error === 'token_refused') {
      step.value = 1
      invalid.value = 'token'
    }
    error.value = FAILURE[data.setup.error]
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
    error.value = `${host.value} not reachable from this browser`
  }
}

function retry() {
  if (reach.value === 'bad') probe()
  else start()
}

async function copy() {
  await navigator.clipboard.writeText(rebindLine(name.value))
  copied.value = true
  setTimeout(() => (copied.value = false), 1500)
}

function open() {
  location.assign(url.value)
}
</script>

<template>
  <main class="app narrow">
    <header class="top"><h1><Icon name="globe" />Secure address</h1></header>
    <nav class="steps" aria-label="Steps">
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
      <RouterLink v-if="step === 3" class="icon-btn" :to="{ name: 'logs', query: { plugin: 'core' } }" aria-label="Open log"><Icon name="log" /></RouterLink>
    </div>

    <form v-if="step === 1" @submit.prevent="check">
      <div class="field">
        <label for="name"><Icon name="globe" />Name</label>
        <div class="suffix">
          <input id="name" v-model="name" autocomplete="off" autocapitalize="none" spellcheck="false" required :aria-invalid="invalid === 'name'" />
          <span>{{ SUFFIX }}</span>
        </div>
      </div>
      <div class="field">
        <label for="token"><Icon name="key" />DuckDNS token</label>
        <input id="token" v-model="token" type="password" autocomplete="off" spellcheck="false" required :aria-invalid="invalid === 'token'" />
      </div>
      <div class="actions">
        <RouterLink class="btn secondary" :to="leave">Skip for now</RouterLink>
        <button class="btn block" :disabled="busy">Next<Icon name="next" /></button>
      </div>
    </form>

    <form v-else-if="step === 2" @submit.prevent="start">
      <div class="field">
        <label for="ip"><Icon name="wifi" />LAN IP</label>
        <input id="ip" v-model="ip" inputmode="decimal" autocomplete="off" required :aria-invalid="invalid === 'ip'" />
      </div>
      <div class="actions">
        <button class="btn secondary" type="button" aria-label="Back" @click="step = 1"><Icon name="back" /></button>
        <button class="btn block" :disabled="busy">Next<Icon name="next" /></button>
      </div>
    </form>

    <template v-else-if="step === 3">
      <section class="card">
        <ul class="events checks">
          <li v-for="c in checks" :key="c.icon">
            <span :class="['ico', c.mark]" role="img" :aria-label="MARK_LABEL[c.mark]"><Icon :name="MARK_ICON[c.mark]" /></span>
            <span class="muted"><Icon :name="c.icon" /></span>{{ c.text }}
          </li>
        </ul>
      </section>
      <section v-if="reach === 'bad'" class="card fix" aria-label="Fix">
        <h3><Icon name="router" />Router · DNS rebind protection</h3>
        <div class="copy">
          <code>{{ rebindLine(name) }}</code>
          <button type="button" class="icon-btn" :aria-label="copied ? 'Copied' : 'Copy'" @click="copy"><Icon :name="copied ? 'check' : 'copy'" /></button>
        </div>
      </section>
      <div class="actions">
        <template v-if="failed">
          <RouterLink class="btn secondary" :to="leave">Skip for now</RouterLink>
          <button class="btn block" type="button" :disabled="busy" @click="retry"><Icon name="auto" />Retry</button>
        </template>
        <button v-else class="btn block" type="button" disabled><Icon name="auto" />Working</button>
      </div>
    </template>

    <template v-else>
      <div class="done-mark"><Icon name="lock" size="xl" /></div>
      <div class="addr-big">{{ url }}</div>
      <div class="actions"><button class="btn block" type="button" @click="open"><Icon name="ext" />Open</button></div>
    </template>
  </main>
</template>
