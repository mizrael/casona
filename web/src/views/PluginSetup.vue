<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Entry, type FoundItem, type Room } from '../api/client'
import Choice from '../components/Choice.vue'
import Icon from '../components/Icon.vue'
import RoomChips from '../components/RoomChips.vue'
import RoomForm from '../components/RoomForm.vue'
import SchemaForm from '../components/SchemaForm.vue'
import { foundForm, withoutField } from '../found'
import { t } from '../i18n'
import { pluginTitle } from '../integrations'
import { deviceEntities, entityIcon } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { byName } from '../rooms'
import { resideoBlocked, resideoLabels, resideoMethods, resideoSignIn, type ResideoMethod } from '../resideoSetup'
import { tapoGuide } from '../tapoSetup'
import type { IconName } from '../icons'

const PER_SCREEN = 5

const route = useRoute()
const router = useRouter()
const plugin = computed(() => String(route.params.id))
const entryId = computed(() => (typeof route.query.entry === 'string' && plugin.value !== 'mcp' ? route.query.entry : null))
const entryTitle = ref('')
const foundId = computed(() => (typeof route.query.found === 'string' ? Number(route.query.found) : null))
const found = ref<FoundItem | null>(null)
const schema = ref<Record<string, unknown> | null>(null)
let initialSchema: Record<string, unknown> | null = null
const portal = ref<string | null>(null)
const signIn = ref<string | null>(null)
const copied = ref(false)
const callback = `${location.origin}/api/v1/setup/callback`
const flow = ref<string | null>(null)
const done = ref<Entry | null>(null)
const choices = ref<Record<string, number | null>>({})
const page = ref(0)
const adding = ref<string | null>(null)
const busy = ref(false)
const error = ref('')
const title = computed(() => pluginTitle(plugin.value))
const clock = computed(() => plugin.value === 'mcp')
const host = ref('')
const guide = computed(() => plugin.value === 'tapo' && schema.value && !done.value ? tapoGuide(schema.value, error.value) : null)
const showGuide = computed(() => !!guide.value && !entryId.value)
const deviceTitle = computed(() => (guide.value && typeof schema.value?.title === 'string' ? schema.value.title : title.value))
const resideo = computed(() => plugin.value === 'resideo')
const methods = computed(() => (resideo.value && !flow.value && !done.value ? resideoMethods(error.value) : null))
const resideoLink = computed(() => (resideo.value && flow.value && schema.value ? resideoSignIn(schema.value) : null))
const shownError = computed(() => (resideo.value ? (resideoBlocked(error.value) ?? error.value) : error.value))
const token = ref('')
const fingerprint = ref('')
const different = ref(false)
const tokenStep = ref(false)
const prefix = computed(() => fingerprint.value.toUpperCase().replace(/^(.{4})/, '$1 '))
const stepIcons = computed<IconName[]>(() => {
  if (clock.value) return ['wifi', 'shield', 'key', 'house']
  if (entryId.value) return ['key', 'user']
  return portal.value ? ['key', 'user', 'house'] : ['key', 'house']
})
const step = computed(() => {
  if (done.value) return stepIcons.value.length
  if (clock.value) return tokenStep.value ? 3 : fingerprint.value ? 2 : 1
  return signIn.value || busy.value ? 2 : 1
})
const added = computed(() => (done.value ? byName([...live.devices.values()].filter((d) => d.entry === done.value?.id)) : []))
const pages = computed(() => Math.max(1, Math.ceil(added.value.length / PER_SCREEN)))
const shown = computed(() => added.value.slice(page.value * PER_SCREEN, (page.value + 1) * PER_SCREEN))

function roomFor(id: string): number | null {
  return id in choices.value ? choices.value[id] : (live.devices.get(id)?.room ?? null)
}

function deviceIcon(id: string): IconName {
  const first = deviceEntities(id, live.entities.values())[0]
  return first ? entityIcon(first) : 'cpu'
}

function created(r: Room) {
  if (adding.value) choices.value[adding.value] = r.id
  adding.value = null
}

onMounted(async () => {
  const returned = typeof route.query.flow === 'string' ? route.query.flow : null
  if (returned) {
    flow.value = returned
    busy.value = true
    await router.replace({ query: entryId.value ? { entry: entryId.value } : {} })
  }
  const [plugins, list, entries] = await Promise.all([
    api.GET('/plugins'),
    foundId.value === null ? null : api.GET('/found'),
    entryId.value === null ? null : api.GET('/entries'),
  ])
  const info = plugins.data?.find((p) => p.id === plugin.value)
  const setup = info?.setup ?? null
  portal.value = info?.oauth_portal ?? null
  found.value = list?.data?.find((f) => f.id === foundId.value && f.plugin === plugin.value) ?? null
  entryTitle.value = entries?.data?.find((e) => e.id === entryId.value)?.title ?? ''
  if (setup && entryId.value) initialSchema = withoutField(setup, 'host')
  else initialSchema = setup && found.value ? foundForm(setup, found.value.prefill) : setup
  schema.value = initialSchema
  const empty = !Object.keys((initialSchema?.properties as object | undefined) ?? {}).length
  if (returned || (entryId.value && initialSchema && empty)) await submit({})
})

async function copy() {
  await navigator.clipboard.writeText(callback)
  copied.value = true
  setTimeout(() => (copied.value = false), 1500)
}

function restart() {
  signIn.value = null
  flow.value = null
  error.value = ''
  token.value = ''
  fingerprint.value = ''
  different.value = false
  tokenStep.value = false
}

function resideoBack() {
  restart()
  schema.value = initialSchema
}

function choose(method: ResideoMethod) {
  submit({ method })
}

function clockBack() {
  const compare = tokenStep.value
  restart()
  if (compare) submit({ host: host.value })
}

async function submit(data: Record<string, unknown>) {
  if (guide.value && !flow.value) host.value = found.value?.address ?? String(data.host ?? '')
  busy.value = true
  error.value = ''
  signIn.value = null
  let result
  try {
    result = flow.value
      ? await api.POST('/setup/{flow}', { params: { path: { flow: flow.value } }, body: { data } })
      : entryId.value
      ? await api.POST('/entries/{id}/setup', { params: { path: { id: entryId.value } }, body: { data } })
      : await api.POST('/plugins/{id}/setup', {
          params: { path: { id: plugin.value } },
          body: { data, found: found.value?.id ?? null, address: found.value?.address ?? null },
        })
  } catch {
    error.value = t('common.error')
    return
  } finally {
    busy.value = false
  }
  if (!result.data) {
    error.value = result.response.status === 504 ? t('common.noAnswer') : errorText(result.error)
    if (clock.value && result.response.status === 404) {
      restart()
      error.value = t('common.retry')
    } else if (clock.value && error.value === 'Certificate changed: set the device up again') {
      token.value = ''
      tokenStep.value = false
      different.value = true
    }
    if (resideo.value && (resideoBlocked(error.value) || result.response.status === 404)) {
      flow.value = null
      schema.value = initialSchema
    }
    if (result.response.status === 404) {
      if (guide.value && flow.value) {
        schema.value = initialSchema
        host.value = ''
        error.value = t('common.retry')
      }
      flow.value = null
    }
    return
  }
  if (result.data.type === 'redirect') {
    signIn.value = result.data.url
  } else if (result.data.type === 'form') {
    flow.value = result.data.flow
    schema.value = result.data.schema
    if (clock.value) {
      const fields = schema.value?.properties as { confirm?: { const?: string }; token?: object }
      if (fields.confirm?.const) fingerprint.value = fields.confirm.const
      tokenStep.value = !!fields.token
    }
  } else if (entryId.value) {
    await router.replace({ name: 'device-group', params: { entry: result.data.entry.id } })
  } else {
    token.value = ''
    done.value = result.data.entry
  }
}

async function finish() {
  if (page.value < pages.value - 1) {
    page.value++
    return
  }
  busy.value = true
  error.value = ''
  try {
    const changed = Object.entries(choices.value).filter(([id, room]) => (live.devices.get(id)?.room ?? null) !== room)
    for (const [id, room] of changed) {
      const result = await api.PATCH('/devices/{id}', { params: { path: { id } }, body: { room } })
      if (!result.response.ok) {
        error.value = errorText(result.error)
        return
      }
    }
    if (clock.value && added.value[0]) await router.push({ name: 'device', params: { id: added.value[0].id } })
    else await router.push({ name: 'device-group', params: { entry: done.value?.id } })
  } catch {
    error.value = t('common.error')
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <button v-if="clock && fingerprint && !done" class="icon-btn" type="button" :disabled="busy" :aria-label="t('common.back')" @click="clockBack"><Icon name="back" /></button>
      <button v-else-if="signIn" class="icon-btn" type="button" :aria-label="t('common.back')" @click="restart"><Icon name="back" /></button>
      <button v-else-if="resideo && flow && !done" class="icon-btn" type="button" :aria-label="t('common.back')" @click="resideoBack"><Icon name="back" /></button>
      <RouterLink v-else-if="!done" class="icon-btn" :to="entryId ? { name: 'device-group', params: { entry: entryId } } : found ? { name: 'found' } : { name: 'integration', params: { id: plugin } }" :aria-label="t('common.back')">
        <Icon name="back" />
      </RouterLink>
      <h1 v-if="entryId"><span :class="['mono', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span>{{ entryTitle }}</h1>
      <h1 v-else-if="guide">
        <span class="mono tapo" aria-hidden="true">{{ deviceTitle.charAt(0) }}</span>
        <span>{{ deviceTitle }}<small v-if="host && flow" class="setup-host">{{ host }}</small></span>
      </h1>
      <h1 v-else><span v-if="done || clock" :class="['mono', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span>{{ title }}</h1>
    </header>
    <nav v-if="portal || done || clock" class="steps" :aria-label="t('common.steps')">
      <span v-for="(icon, i) in stepIcons" :key="i" :class="{ now: step === i + 1, done: step > i + 1, bad: clock && (different || error) }" :aria-current="step === i + 1 ? 'step' : undefined">
        <Icon :name="step > i + 1 ? 'check' : icon" />{{ i + 1 }}
      </span>
    </nav>
    <RoomForm v-if="done && adding" @saved="created" />
    <template v-else-if="done">
      <section v-if="added.length" class="card">
        <div v-for="d in shown" :key="d.id" class="devrow">
          <div class="row">
            <span class="ico"><Icon :name="deviceIcon(d.id)" /></span>
            <span class="name">{{ d.name }}<small v-if="clock" class="clock-pin"><Icon name="shield" />{{ prefix }}</small><small v-else-if="d.model">{{ d.model }}</small></span>
          </div>
          <RoomChips :model-value="roomFor(d.id)" :rooms="layout.rooms" :label="d.name" @update:model-value="choices[d.id] = $event" @new="adding = d.id" />
        </div>
      </section>
      <div v-else class="empty" role="status" :aria-label="t('setup.waiting')"><Icon name="wifi" /></div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button v-if="page > 0" class="btn secondary" type="button" :aria-label="t('common.back')" @click="page--"><Icon name="back" /></button>
        <button class="btn block" type="button" :disabled="busy || (clock && !added.length)" @click="finish">
          <template v-if="page < pages - 1">{{ t('common.next') }}<Icon name="next" /></template>
          <template v-else><Icon name="check" />{{ t('common.done') }}</template>
        </button>
      </div>
    </template>
    <template v-else-if="signIn || (busy && flow && portal)">
      <div class="center sign-in">
        <span :class="['mono', 'lg', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span>
        <div class="sign-in-arrow" aria-hidden="true"><Icon name="arrow" /><Icon name="house" size="lg" /></div>
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <a v-if="signIn" class="btn block" :href="signIn" rel="noreferrer"><Icon name="ext" />{{ t('setup.signInWith', { name: title }) }}</a>
      </div>
    </template>
    <template v-else-if="schema">
      <div v-if="portal" class="field">
        <label for="callback"><Icon name="ext" />{{ t('setup.redirect') }}</label>
        <div class="copy">
          <code id="callback">{{ callback }}</code>
          <button type="button" class="icon-btn" :aria-label="copied ? t('common.copied') : t('common.copy')" @click="copy"><Icon :name="copied ? 'check' : 'copy'" /></button>
        </div>
        <a class="btn secondary" :href="portal" target="_blank" rel="noopener noreferrer"><Icon name="ext" />{{ t('setup.portal', { name: title }) }}</a>
      </div>
      <section v-if="found && (!guide || !flow)" class="card found-head">
        <div class="row">
          <span :class="['mono', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span>
          <span class="name">{{ found.name }}<small>{{ found.address }}</small></span>
          <span class="pill ok" role="img" :aria-label="t('setup.found')"><Icon name="wifi" /></span>
        </div>
      </section>
      <div v-else-if="!portal && !clock && !guide && !entryId" class="center setup-mark"><span :class="['mono', 'lg', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span></div>
      <section v-if="guide && showGuide && (!found || flow || error)" class="card setup-help" :role="guide.retry ? 'alert' : 'status'">
        <h2 :class="{ error: guide.retry }"><Icon :name="guide.retry ? 'warn' : guide.icon" />{{ guide.heading }}</h2>
        <p>{{ guide.body }}</p>
        <p v-if="guide.path" class="setup-path">{{ guide.path }}</p>
        <p v-if="guide.hint">{{ guide.hint }}</p>
        <a v-if="guide.link" :href="guide.link.href" target="_blank" rel="noopener noreferrer">{{ guide.link.label }}<Icon name="ext" /></a>
      </section>
      <a v-if="resideoLink" class="btn secondary block" :href="resideoLink" target="_blank" rel="noopener noreferrer"><Icon name="ext" />{{ t('resideo.open') }}</a>
      <div v-if="(error && (!guide?.retry || !showGuide)) || different" class="errbox" role="alert">
        <Icon name="err" />{{ different ? t('clock.mismatch') : shownError }}
        <RouterLink class="icon-btn" :to="{ name: 'logs', query: { plugin } }" :aria-label="t('common.openLog')"><Icon name="log" /></RouterLink>
      </div>
      <div v-if="methods">
        <Choice v-for="m in methods" :key="m.method" :icon="m.icon" :label="m.label" :pressed="m.first" :disabled="busy" @pick="choose(m.method)" />
      </div>
      <SchemaForm v-else-if="!clock" :key="flow ?? 'first'" :schema="schema" :busy="busy" :labels="resideo ? resideoLabels() : guide?.labels" :retry="guide?.retry" @submit="submit" />
      <form v-else-if="!fingerprint" @submit.prevent="submit({ host })">
        <div class="field">
          <label for="ip"><Icon name="wifi" />{{ t('clock.ip') }}</label>
          <input id="ip" v-model.trim="host" inputmode="decimal" pattern="[0-9.]{7,15}" autocomplete="off" :disabled="busy" required />
        </div>
        <div class="actions"><button class="btn block" :disabled="busy">{{ t('common.next') }}<Icon name="next" /></button></div>
      </form>
      <template v-else-if="!tokenStep">
        <section class="card">
          <div class="fp">{{ prefix }}</div>
          <div class="vs"><Icon :name="different ? 'x' : 'shield'" size="lg" /></div>
          <div class="clockface" role="img" :aria-label="t('clock.compare')">
            <div class="small"><Icon name="shield" />TLS</div>
            <div class="glow">•••• ••••</div>
          </div>
        </section>
        <div class="actions">
          <button v-if="different" class="btn block" type="button" @click="restart"><Icon name="auto" />{{ t('clock.restart') }}</button>
          <template v-else>
            <button class="btn secondary" type="button" :disabled="busy" @click="different = true"><Icon name="x" />{{ t('clock.different') }}</button>
            <button class="btn block" type="button" :disabled="busy" @click="submit({ confirm: fingerprint })"><Icon name="check" />{{ t('clock.same') }}</button>
          </template>
        </div>
      </template>
      <form v-else @submit.prevent="submit({ token })">
        <section class="card">
          <div class="clockface" role="img" :aria-label="t('clock.code')">
            <div class="small"><Icon name="lock" />TLS</div>
            <div class="glow">••• •••</div>
          </div>
          <a class="btn secondary block" :href="`https://${host}/agent`" target="_blank" rel="noopener noreferrer"><Icon name="ext" />{{ host }}/agent</a>
        </section>
        <div class="field clock-token">
          <label for="tok"><Icon name="key" />{{ t('clock.token') }}</label>
          <input id="tok" v-model.trim="token" type="password" autocomplete="off" :aria-invalid="!!error" :disabled="busy" required />
        </div>
        <div class="actions"><button class="btn block" :disabled="busy">{{ t('clock.pair') }}<Icon name="next" /></button></div>
      </form>
    </template>
  </main>
</template>
