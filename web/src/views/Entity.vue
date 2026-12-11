<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import type { Event } from '../api/client'
import CameraView from '../components/CameraView.vue'
import Chart from '../components/Chart.vue'
import Icon from '../components/Icon.vue'
import Thermostat from '../components/Thermostat.vue'
import Timeline from '../components/Timeline.vue'
import { command, commandError } from '../commands'
import { DAY, changes, clock, loadHistory, numericPoints, segments, type Change } from '../history'
import { entityIcon, formatState, number, shortUnit, type Thermostat as ThermostatState } from '../kinds'
import { live } from '../live'
import { roomIcon } from '../rooms'
import { isAdmin } from '../session'
import type { IconName } from '../icons'

const MAX_LIVE = 500
const route = useRoute()
const id = computed(() => String(route.params.id))
const entity = computed(() => live.entities.get(id.value))
const device = computed(() => (entity.value ? live.devices.get(entity.value.device) : undefined))
const events = ref<Event[]>([])
const extra = ref<Change[]>([])
const seen = ref<Event[]>([])
const now = ref(Date.now())
const busy = ref(false)

async function load() {
  now.value = Date.now()
  extra.value = []
  seen.value = []
  events.value = await loadHistory(id.value, now.value)
}

onMounted(load)
watch(id, load)
watch(
  () => entity.value && [entity.value.state, entity.value.available],
  (v, old) => {
    if (!entity.value || !old || JSON.stringify(v) === JSON.stringify(old)) return
    now.value = Date.now()
    extra.value.push({ t: now.value, state: entity.value.available ? entity.value.state : null, source: '' })
    if (extra.value.length > MAX_LIVE) extra.value.splice(0, extra.value.length - MAX_LIVE)
  },
)

watch(
  () => live.event,
  (e) => {
    if (!e || (e.data as { entity?: string }).entity !== id.value || events.value.some((x) => x.id === e.id)) return
    seen.value.push(e)
    if (seen.value.length > MAX_LIVE) seen.value.splice(0, seen.value.length - MAX_LIVE)
  },
)

const history = computed(() => [...changes(events.value), ...extra.value].filter((c) => c.t >= now.value - DAY))
const points = computed(() =>
  numericPoints(history.value, entity.value?.kind === 'thermostat' ? (s) => (s as ThermostatState | null)?.current : undefined),
)
const bars = computed(() => segments(history.value, entity.value?.state === true, now.value))
const recent = computed(() => history.value.slice(-5).reverse())
const motions = computed(() =>
  [...events.value, ...seen.value]
    .filter((e) => e.type.endsWith('.motion_detected') || e.type.endsWith('.person_detected'))
    .slice(-5)
    .reverse(),
)
const presses = computed(() =>
  events.value
    .filter((e) => e.type === 'command.sent')
    .slice(-5)
    .reverse(),
)
const unit = computed(() => (entity.value?.kind === 'thermostat' ? '°' : shortUnit(entity.value?.unit)))

function sourceIcon(source: string): IconName {
  if (source.startsWith('user:')) return 'user'
  if (source.startsWith('automation:')) return 'zap'
  return 'cpu'
}

async function run(name: string) {
  if (!entity.value) return
  busy.value = true
  await command(entity.value.id, name)
  busy.value = false
}
</script>

<template>
  <main class="app">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'room', params: { name: device?.room ?? '' } }" aria-label="Back"><Icon name="back" /></RouterLink>
      <h1>
        {{ entity?.name ?? '' }}
        <span v-if="device" class="pill"><Icon :name="roomIcon(device.room ?? null)" />{{ device.room ?? device.name }}</span>
      </h1>
      <RouterLink v-if="device && isAdmin()" class="icon-btn" :to="{ name: 'device-edit', params: { id: device.id } }" aria-label="Edit device"><Icon name="edit" /></RouterLink>
    </header>
    <p class="error" role="alert">{{ commandError }}</p>
    <div v-if="entity" :class="['device', { 'off-line': !entity.available }]">
      <section v-if="entity.kind === 'sensor'" class="card hero">
        <div class="now">{{ entity.available ? number(entity.state) : '–' }}<small>{{ entity.unit }}</small></div>
      </section>
      <section v-else-if="entity.kind === 'binary'" class="card hero">
        <div :class="['done-mark', { off: entity.state !== true }]"><Icon :name="entityIcon(entity)" size="xl" /></div>
        <span :class="['pill', 'state', entity.state === true ? 'hot' : 'ok']">{{ formatState(entity) }}</span>
      </section>
      <section v-else-if="entity.kind === 'switch'" class="card hero">
        <button
          class="power"
          type="button"
          role="switch"
          :aria-checked="entity.state === true"
          :aria-label="entity.name"
          :disabled="!entity.available || busy"
          @click="run(entity.state === true ? 'turn_off' : 'turn_on')"
        >
          <Icon name="bulb" size="xl" />
        </button>
      </section>
      <section v-else-if="entity.kind === 'button'" class="card hero">
        <button class="power" type="button" :aria-label="entity.name" :disabled="!entity.available || busy" @click="run('press')">
          <Icon name="hand" size="xl" />
        </button>
      </section>
      <Thermostat v-else-if="entity.kind === 'thermostat'" :entity="entity" />
      <CameraView v-else-if="entity.kind === 'camera'" :entity="entity.id" />

      <section class="card" :aria-label="entity.kind === 'camera' ? 'Motion' : 'Last 24 hours'">
        <h3 v-if="entity.kind === 'camera'"><Icon name="motion" />Motion</h3>
        <h3 v-else><Icon name="clock" />24 h</h3>
        <Chart v-if="entity.kind === 'sensor' || entity.kind === 'thermostat'" :points="points" :unit="unit" :label="entity.name" :now="now" />
        <template v-else-if="entity.kind === 'binary' || entity.kind === 'switch'">
          <Timeline :segments="bars" :label="entity.name" />
          <ul class="events">
            <li v-for="c in recent" :key="c.t">
              <span :class="['pill', { hot: c.state === true, ok: c.state === false }]">{{ c.state === true ? 'On' : c.state === false ? 'Off' : '–' }}</span>
              <span v-if="c.source" class="by"><Icon :name="sourceIcon(c.source)" /></span>
              <time>{{ clock(c.t) }}</time>
            </li>
          </ul>
        </template>
        <ul v-else-if="entity.kind === 'camera'" class="events">
          <li v-for="e in motions" :key="e.id">
            <span class="ico on"><Icon :name="e.type.endsWith('.person_detected') ? 'user' : 'motion'" /></span>
            <time>{{ clock(e.time) }}</time>
          </li>
        </ul>
        <ul v-else-if="entity.kind === 'button'" class="events">
          <li v-for="e in presses" :key="e.id">
            <span class="ico on"><Icon name="hand" /></span>
            <span class="by"><Icon :name="sourceIcon(e.source)" /></span>
            <time>{{ clock(e.time) }}</time>
          </li>
        </ul>
      </section>
    </div>
    <div v-else-if="live.ready" class="empty" role="img" aria-label="Not found"><Icon name="x" /></div>
  </main>
</template>
