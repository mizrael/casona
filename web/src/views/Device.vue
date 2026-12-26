<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, type Entity, type PluginInfo } from '../api/client'
import EntityMain from '../components/EntityMain.vue'
import Icon from '../components/Icon.vue'
import { command, commandError } from '../commands'
import { clock, useHistory } from '../history'
import { t } from '../i18n'
import { PRIMARY, deviceEntities, formatState } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { roomOf } from '../rooms'
import { pluginTitle } from '../integrations'
import { isAdmin } from '../session'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.id))
const device = computed(() => live.devices.get(id.value))
usePageTitle(() => device.value?.name)
const room = computed(() => roomOf(layout.rooms, device.value))
const entities = computed(() => deviceEntities(id.value, live.entities.values()))
const picked = ref('')
const onlyButtons = computed(() => entities.value.every((e) => e.kind === 'button'))
const reads = computed(() => (onlyButtons.value ? entities.value : entities.value.filter((e) => e.kind !== 'button')))
const buttons = computed(() => (onlyButtons.value ? [] : entities.value.filter((e) => e.kind === 'button')))
const selected = computed(() => reads.value.find((e) => e.key === picked.value) ?? reads.value[0])
const ids = computed(() => [...new Set([selected.value?.id, ...entities.value.filter((e) => e.kind === 'button').slice(0, 2).map((e) => e.id)].filter((x): x is string => !!x))])
const pressing = ref('')
const history = useHistory(() => ids.value)

watch(
  () => [id.value, route.query.tile],
  () => (picked.value = typeof route.query.tile === 'string' ? route.query.tile : ''),
  { immediate: true },
)

function tileText(e: Entity): string {
  if (e.kind === 'camera') return ''
  if (e.kind === 'button') {
    const last = history.eventsOf(e.id).filter((x) => x.type === 'command.sent').at(-1)
    return last ? clock(last.time) : ''
  }
  return formatState(e)
}

function pick(e: Entity) {
  picked.value = e.key
  router.replace({ query: { ...route.query, tile: e.key } })
}

const plugins = ref<PluginInfo[]>([])
const plugin = computed(() => plugins.value.find((p) => p.id === device.value?.plugin))
const pluginOff = computed(() => plugin.value?.enabled === false)
const switching = ref(false)

onMounted(async () => {
  if (isAdmin()) plugins.value = (await api.GET('/plugins')).data ?? []
})

async function turnOn() {
  switching.value = true
  await api.PATCH('/devices/{id}', { params: { path: { id: id.value } }, body: { enabled: true } })
  switching.value = false
}

async function press(e: Entity) {
  pressing.value = e.id
  await command(e.id, 'press')
  pressing.value = ''
}

function back() {
  if (window.history.state?.back) router.back()
  else router.push('/')
}
</script>

<template>
  <main class="app" :class="{ narrow: selected?.kind === 'camera' || selected?.kind === 'button' }">
    <header class="top device-header">
      <button class="icon-btn" type="button" :aria-label="t('common.back')" @click="back"><Icon name="back" /></button>
      <div v-if="device" class="name">
        <h1>{{ device.name }}</h1>
        <small class="where">{{ room?.name ?? t('rooms.none') }}</small>
      </div>
      <RouterLink v-if="device && isAdmin()" class="btn secondary" :to="{ name: 'device-edit', params: { id }, state: { fromDevice: true } }">{{ t('common.edit') }}</RouterLink>
    </header>
    <p class="error" role="alert">{{ commandError }}</p>
    <section v-if="device && !device.enabled" class="card off-blank">
      <strong>{{ pluginOff ? t('device.pluginOff', { name: pluginTitle(device.plugin) }) : t('device.unused') }}</strong>
      <template v-if="isAdmin()">
        <RouterLink v-if="pluginOff" class="btn secondary" :to="{ name: 'integration-info', params: { id: device.plugin } }">{{ t('device.openPlugin', { name: pluginTitle(device.plugin) }) }}</RouterLink>
        <button v-else class="btn" type="button" :disabled="switching" @click="turnOn">{{ t('device.use') }}</button>
      </template>
    </section>
    <template v-else-if="device && selected">
      <div v-if="reads.length > 1" class="reads" role="group" :aria-label="t('device.show')">
        <button v-for="e in reads" :key="e.id" type="button" :aria-pressed="e.id === selected.id" @click="pick(e)">
          <span>{{ e.name }}</span><b>{{ tileText(e) }}</b>
        </button>
      </div>
      <EntityMain
        :key="selected.id"
        :entity="selected"
        :control="PRIMARY.includes(selected.kind)"
        :changes="history.changesOf(selected.id)"
        :events="history.eventsOf(selected.id)"
        :now="history.now.value"
      />
      <section v-if="buttons.length" class="card list device-buttons">
        <div v-for="b in buttons" :key="b.id" class="row">
          <span class="name">{{ b.name }}<small v-if="tileText(b)">{{ t('device.lastPressed', { time: tileText(b) }) }}</small></span>
          <button class="btn secondary" type="button" :disabled="!b.available || pressing === b.id" @click="press(b)">{{ t('device.press') }}</button>
        </div>
      </section>
    </template>
    <div v-else-if="live.ready" class="empty" role="img" :aria-label="t('common.notFound')"><Icon name="x" /></div>
  </main>
</template>
