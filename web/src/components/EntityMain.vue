<script setup lang="ts">
import { computed, ref } from 'vue'
import type { Entity, Event } from '../api/client'
import { command } from '../commands'
import { streamsAlways } from '../devices'
import { clock, numericPoints, segments, type Change } from '../history'
import { t, type Key } from '../i18n'
import { current, deviceEntities, formatState, number, shortUnit } from '../kinds'
import { live } from '../live'
import type { IconName } from '../icons'
import CameraView from './CameraView.vue'
import Chart from './Chart.vue'
import Dimmer from './Dimmer.vue'
import Icon from './Icon.vue'
import MediaPlayer from './MediaPlayer.vue'
import Thermostat from './Thermostat.vue'
import Timeline from './Timeline.vue'

const props = defineProps<{ entity: Entity; control: boolean; changes: Change[]; events: Event[]; now: number }>()
const history = computed(() => !props.control || props.entity.kind === 'thermostat' || props.entity.kind === 'switch')
const busy = ref(false)
const alwaysOn = computed(() => {
  const device = live.devices.get(props.entity.device)
  return !!device && streamsAlways(device, deviceEntities(device.id, live.entities.values()))
})

const unit = computed(() => (props.entity.kind === 'thermostat' ? '°' : shortUnit(props.entity.unit)))
const points = computed(() => numericPoints(props.changes, props.entity.kind === 'thermostat' ? (s) => current({ ...props.entity, state: s }) : undefined))
const bars = computed(() => segments(props.changes, props.entity.state === true, props.now))
const recent = computed(() => props.changes.slice(-5).reverse())
const motions = computed(() =>
  props.events
    .filter((e) => e.type.endsWith('.motion_detected') || e.type.endsWith('.person_detected'))
    .slice(-5)
    .reverse(),
)
const presses = computed(() =>
  props.events
    .filter((e) => e.type === 'command.sent')
    .slice(-5)
    .reverse(),
)

function sourceLabel(source: string): Key {
  if (source.startsWith('user:')) return 'device.byPerson'
  if (source.startsWith('automation:')) return 'device.byAutomation'
  return 'device.byDevice'
}

function sourceIcon(source: string): IconName {
  if (source.startsWith('user:')) return 'user'
  if (source.startsWith('automation:')) return 'zap'
  return 'cpu'
}

async function run(name: string) {
  busy.value = true
  await command(props.entity.id, name)
  busy.value = false
}
</script>

<template>
  <div :class="['entity-main', { pair: control && history, 'off-line': !entity.available }]">
    <Thermostat v-if="control && entity.kind === 'thermostat'" :entity="entity" />
    <MediaPlayer v-else-if="control && entity.kind === 'media_player'" :entity="entity" />
    <Dimmer v-else-if="control && entity.kind === 'dimmer'" :entity="entity" />
    <section v-else-if="control && entity.kind === 'switch'" class="card hero" :aria-label="entity.name">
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
    <section v-else-if="control && entity.kind === 'button'" class="card hero" :aria-label="entity.name">
      <button class="power" type="button" :aria-label="entity.name" :disabled="!entity.available || busy" @click="run('press')">
        <Icon name="hand" size="xl" />
      </button>
    </section>
    <section v-else-if="entity.kind === 'camera'" class="card" :aria-label="entity.name">
      <CameraView :entity="entity.id" :manual="!alwaysOn" />
      <ul class="events">
        <li v-for="e in motions" :key="e.id">
          <span class="ico on"><Icon :name="e.type.endsWith('.person_detected') ? 'user' : 'motion'" /></span>
          <time>{{ clock(e.time) }}</time>
        </li>
      </ul>
    </section>
    <section v-if="history && entity.kind !== 'camera'" class="card" :aria-label="entity.name">
      <h3>{{ t('device.last24') }}</h3>
      <template v-if="entity.kind === 'sensor' || entity.kind === 'thermostat'">
        <p v-if="!control" class="now">{{ formatState(entity) }}</p>
        <Chart :series="[{ points, unit, label: entity.name }]" :now="now" />
      </template>
      <template v-else-if="entity.kind === 'binary' || entity.kind === 'switch'">
        <p v-if="!control" class="now">{{ formatState(entity) }}</p>
        <Timeline :segments="bars" :label="entity.name" />
        <ul class="events">
          <li v-for="c in recent" :key="c.t">
            <span>{{ c.state === true ? t('common.on') : c.state === false ? t('common.off') : '–' }}</span>
            <span v-if="c.source" class="by" :title="t(sourceLabel(c.source))"><Icon :name="sourceIcon(c.source)" /></span>
            <time>{{ clock(c.t) }}</time>
          </li>
        </ul>
      </template>
      <ul v-else-if="entity.kind === 'button'" class="events">
        <li v-for="e in presses" :key="e.id">
          <span class="by" :title="t(sourceLabel(e.source))"><Icon :name="sourceIcon(e.source)" /></span>
          <time>{{ clock(e.time) }}</time>
        </li>
      </ul>
      <p v-else class="now">{{ number(current(entity)) }}</p>
    </section>
  </div>
</template>
