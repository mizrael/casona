<script setup lang="ts">
import { computed, ref } from 'vue'
import type { Entity, Widget } from '../api/client'
import type { Metrics } from '../metrics'
import { isAdmin } from '../session'
import { pluginTitle } from '../integrations'
import MetricValue from './MetricValue.vue'
import { command } from '../commands'
import { deviceIcon } from '../devices'
import { t } from '../i18n'
import { current, deviceEntities, formatState, isOn, number, shortUnit, tileIcon } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { deviceSummary, resolve, widgetCamera, widgetIcon, widgetTitle } from '../widgets'
import CameraView from './CameraView.vue'
import ChartBody from './ChartBody.vue'
import Dimmer from './Dimmer.vue'
import Icon from './Icon.vue'
import HealthText from './HealthText.vue'
import Thermostat from './Thermostat.vue'
import Toggle from './Toggle.vue'

const props = defineProps<{ widget: Widget; preview?: boolean; metrics?: Metrics }>()
const r = computed(() => resolve(props.widget, { devices: live.devices, entities: live.entities, rooms: layout.rooms }))
const title = computed(() => props.widget.metric ? props.widget.title || pluginTitle(props.widget.metric.plugin) : widgetTitle(props.widget, r.value))
const icon = computed(() => widgetIcon(props.widget, r.value))
const first = computed(() => r.value?.entities[0])
const link = computed(() =>
  first.value ? { name: 'device', params: { id: first.value.device }, query: { tile: first.value.key } } : undefined,
)
const wide = computed(() => props.widget.type === 'chart')
const off = computed(
  () =>
    !!first.value &&
    live.devices.get(first.value.device)?.enabled === false &&
    props.widget.type !== 'chart' &&
    (props.widget.type !== 'group' || !!r.value?.device),
)
const cameraManual = computed(() => {
  const device = first.value && live.devices.get(first.value.device)
  return !!widgetCamera(device, live.entities.values())?.manual
})
const busy = ref(false)
const rows = computed(() => {
  const devices = r.value?.devices ?? []
  const ids = new Set(devices.map((d) => d.id))
  const byDevice = new Map<string, Entity[]>()
  for (const e of live.entities.values()) {
    if (!ids.has(e.device)) continue
    const list = byDevice.get(e.device)
    if (list) list.push(e)
    else byDevice.set(e.device, [e])
  }
  return new Map(
    devices.map((device) => {
      const id = device.id
      const list = byDevice.get(id) ?? []
      const first = deviceEntities(id, list)[0]
      return [id, { icon: deviceIcon(device, first), summary: deviceSummary(id, list), camera: widgetCamera(device, list) }]
    }),
  )
})

async function run(name: string) {
  if (!first.value) return
  busy.value = true
  await command(first.value.id, name)
  busy.value = false
}

</script>

<template>
  <section v-if="!widget.metric || isAdmin()" :class="['w', { wide, off }]" :aria-label="title || t('common.unavailable')" :inert="preview">
    <slot />
    <MetricValue v-if="widget.metric" :source="widget.metric" :title="widget.title" :snapshot="metrics" />
    <template v-else-if="!r">
      <h2><Icon :name="icon" />{{ title }}</h2>
      <div class="empty" role="img" :aria-label="t('common.unavailable')"><Icon name="warn" /></div>
    </template>
    <template v-else-if="off && first">
      <h2><RouterLink :to="link!"><Icon :name="tileIcon(first)" />{{ title }}</RouterLink></h2>
      <div class="empty" role="img" :aria-label="t('common.off')"><Icon name="power" /></div>
    </template>
    <template v-else-if="widget.type === 'value' && first">
      <h2><RouterLink :to="link!"><Icon :name="tileIcon(first)" />{{ title }}</RouterLink></h2>
      <div v-if="first.kind === 'binary'" class="big-pill"><span :class="['pill', first.state === true ? 'hot' : 'ok']">{{ formatState(first) }}</span></div>
      <div v-else :class="['big', 'value', { 'off-line': !first.available }]">
        {{ first.available ? number(current(first)) : '–' }}<small>{{ first.kind === 'thermostat' ? '°' : shortUnit(first.unit) }}</small>
      </div>
    </template>
    <template v-else-if="widget.type === 'control' && first">
      <h2><RouterLink :to="link!"><Icon :name="tileIcon(first)" />{{ title }}</RouterLink></h2>
      <Thermostat v-if="first.kind === 'thermostat'" :entity="first" compact />
      <Dimmer v-else-if="first.kind === 'dimmer'" :key="first.id" :entity="first" />
      <div v-else-if="first.kind === 'switch'" class="row">
        <span :class="['ico', { on: first.state === true }]"><Icon name="bulb" /></span>
        <span class="name">{{ first.name }}</span>
        <Toggle :on="first.state === true" :label="first.name" :disabled="!first.available || busy" @toggle="run(first.state === true ? 'turn_off' : 'turn_on')" />
      </div>
      <button v-else class="btn block" type="button" :disabled="!first.available || busy" @click="run('press')"><Icon name="hand" />{{ first.name }}</button>
    </template>
    <template v-else-if="widget.type === 'chart'">
      <h2><Icon name="chart" />{{ title }}</h2>
      <ChartBody :entities="r.entities" />
    </template>
    <template v-else-if="widget.type === 'camera' && first">
      <h2><RouterLink :to="link!"><Icon name="video" />{{ title }}</RouterLink></h2>
      <CameraView :entity="first.id" :manual="cameraManual" />
    </template>
    <template v-else-if="widget.type === 'group'">
      <h2><Icon :name="icon" />{{ title }}</h2>
      <template v-if="r.device">
        <RouterLink
          v-for="e in r.entities"
          :key="e.id"
          class="row"
          :to="{ name: 'device', params: { id: e.device }, query: { tile: e.key } }"
        >
          <span :class="['ico', { on: isOn(e) }]"><Icon :name="tileIcon(e)" /></span>
          <span class="name">{{ e.name }}</span>
          <span class="val">{{ formatState(e) }}</span>
        </RouterLink>
      </template>
      <template v-else>
        <template v-for="d in r.devices" :key="d.id">
          <RouterLink :class="['row', { 'off-line': d.enabled && !d.available, off: !d.enabled }]" :to="{ name: 'device', params: { id: d.id } }">
            <span :class="['ico', { heat: rows.get(d.id)?.icon === 'flame' }]"><Icon :name="rows.get(d.id)?.icon ?? 'cpu'" /></span>
            <span class="name">{{ d.name }}</span>
            <HealthText v-if="!d.enabled" health="off" />
            <span v-else class="val">
              <span v-if="rows.get(d.id)?.summary.pill" :class="['pill', rows.get(d.id)?.summary.pill?.on ? 'hot' : 'ok']">{{ rows.get(d.id)?.summary.pill?.text }}</span>
              {{ rows.get(d.id)?.summary.main }} <small>{{ rows.get(d.id)?.summary.small }}</small>
            </span>
          </RouterLink>
          <CameraView v-if="rows.get(d.id)?.camera && !preview" :entity="rows.get(d.id)!.camera!.entity" :manual="rows.get(d.id)!.camera!.manual" />
        </template>
      </template>
    </template>
  </section>
</template>
