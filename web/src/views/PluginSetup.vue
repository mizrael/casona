<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Entry, type FoundItem, type Room } from '../api/client'
import Icon from '../components/Icon.vue'
import RoomChips from '../components/RoomChips.vue'
import RoomForm from '../components/RoomForm.vue'
import SchemaForm from '../components/SchemaForm.vue'
import { foundForm } from '../found'
import { t } from '../i18n'
import { pluginTitle } from '../integrations'
import { deviceEntities, entityIcon } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { byName } from '../rooms'
import type { IconName } from '../icons'

const PER_SCREEN = 5

const route = useRoute()
const router = useRouter()
const plugin = computed(() => String(route.params.id))
const foundId = computed(() => (typeof route.query.found === 'string' ? Number(route.query.found) : null))
const found = ref<FoundItem | null>(null)
const schema = ref<Record<string, unknown> | null>(null)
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
const stepIcons = computed<IconName[]>(() => (portal.value ? ['key', 'user', 'house'] : ['key', 'house']))
const step = computed(() => (done.value ? stepIcons.value.length : signIn.value || busy.value ? 2 : 1))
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
    await router.replace({ query: {} })
  }
  const [plugins, list] = await Promise.all([api.GET('/plugins'), foundId.value === null ? null : api.GET('/found')])
  const info = plugins.data?.find((p) => p.id === plugin.value)
  const setup = info?.setup ?? null
  portal.value = info?.oauth_portal ?? null
  found.value = list?.data?.find((f) => f.id === foundId.value && f.plugin === plugin.value) ?? null
  schema.value = setup && found.value ? foundForm(setup, found.value.prefill) : setup
  if (returned) await submit({})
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
}

async function submit(data: Record<string, unknown>) {
  busy.value = true
  error.value = ''
  signIn.value = null
  const result = flow.value
    ? await api.POST('/setup/{flow}', { params: { path: { flow: flow.value } }, body: { data } })
    : await api.POST('/plugins/{id}/setup', {
        params: { path: { id: plugin.value } },
        body: { data, found: found.value?.id ?? null, address: found.value?.address ?? null },
      })
  busy.value = false
  if (!result.data) {
    error.value = result.response.status === 504 ? t('common.noAnswer') : errorText(result.error)
    if (result.response.status === 404) flow.value = null
    return
  }
  if (result.data.type === 'redirect') {
    signIn.value = result.data.url
  } else if (result.data.type === 'form') {
    flow.value = result.data.flow
    schema.value = result.data.schema
  } else {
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
    await router.push({ name: 'device-group', params: { entry: done.value?.id } })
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
      <button v-if="signIn" class="icon-btn" type="button" :aria-label="t('common.back')" @click="restart"><Icon name="back" /></button>
      <RouterLink v-else-if="!done" class="icon-btn" :to="found ? { name: 'found' } : { name: 'integration', params: { id: plugin } }" :aria-label="t('common.back')">
        <Icon name="back" />
      </RouterLink>
      <h1><span v-if="done" :class="['mono', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span>{{ title }}</h1>
    </header>
    <nav v-if="portal || done" class="steps" :aria-label="t('common.steps')">
      <span v-for="(icon, i) in stepIcons" :key="i" :class="{ now: step === i + 1, done: step > i + 1 }" :aria-current="step === i + 1 ? 'step' : undefined">
        <Icon :name="step > i + 1 ? 'check' : icon" />{{ i + 1 }}
      </span>
    </nav>
    <RoomForm v-if="done && adding" @saved="created" />
    <template v-else-if="done">
      <section v-if="added.length" class="card">
        <div v-for="d in shown" :key="d.id" class="devrow">
          <div class="row">
            <span class="ico"><Icon :name="deviceIcon(d.id)" /></span>
            <span class="name">{{ d.name }}<small v-if="d.model">{{ d.model }}</small></span>
          </div>
          <RoomChips :model-value="roomFor(d.id)" :rooms="layout.rooms" :label="d.name" @update:model-value="choices[d.id] = $event" @new="adding = d.id" />
        </div>
      </section>
      <div v-else class="empty" role="status" :aria-label="t('setup.waiting')"><Icon name="wifi" /></div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button v-if="page > 0" class="btn secondary" type="button" :aria-label="t('common.back')" @click="page--"><Icon name="back" /></button>
        <button class="btn block" type="button" :disabled="busy" @click="finish">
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
      <section v-if="found" class="card found-head">
        <div class="row">
          <span :class="['mono', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span>
          <span class="name">{{ found.name }}<small>{{ found.address }}</small></span>
          <span class="pill ok" role="img" :aria-label="t('setup.found')"><Icon name="wifi" /></span>
        </div>
      </section>
      <div v-else-if="!portal" class="center setup-mark"><span :class="['mono', 'lg', plugin]" aria-hidden="true">{{ title.charAt(0) }}</span></div>
      <div v-if="error" class="errbox" role="alert">
        <Icon name="err" />{{ error }}
        <RouterLink class="icon-btn" :to="{ name: 'logs', query: { plugin } }" :aria-label="t('common.openLog')"><Icon name="log" /></RouterLink>
      </div>
      <SchemaForm :key="flow ?? 'first'" :schema="schema" :busy="busy" @submit="submit" />
    </template>
  </main>
</template>
