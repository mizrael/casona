<script setup lang="ts">
import { computed, ref } from 'vue'
import { command } from '../commands'
import { t } from '../i18n'
import { deviceIcon } from '../devices'
import { deviceHealth } from '../integrations'
import { deviceEntities, formatState, setpoint, number, type DimmerState } from '../kinds'
import { live } from '../live'
import { deviceSummary, type HomeRow } from '../widgets'
import HealthText from './HealthText.vue'
import Icon from './Icon.vue'
import Toggle from './Toggle.vue'

const props = defineProps<{ row: HomeRow; preview?: boolean }>()
const list = computed(() => deviceEntities(props.row.device.id, live.entities.values()))
const main = computed(() => props.row.entity ?? list.value[0])
const health = computed(() => deviceHealth(props.row.device))
const control = computed(() => {
  const e = main.value
  return e && e.available && (e.kind === 'switch' || e.kind === 'dimmer' || e.kind === 'button') ? e : undefined
})
const on = computed(() => {
  const e = control.value
  if (!e) return false
  return e.kind === 'dimmer' ? (e.state as DimmerState | null)?.on === true : e.state === true
})
const value = computed(() => {
  const e = control.value
  if (e?.kind === 'dimmer') return on.value ? `${(e.state as DimmerState).brightness}%` : ''
  if (e) return ''
  if (props.row.entity) {
    const target = props.row.entity.kind === 'thermostat' ? setpoint(props.row.entity) : null
    return target === null ? formatState(props.row.entity) : `${formatState(props.row.entity)} ${t('home.to', { value: `${number(target)}°` })}`
  }
  const s = deviceSummary(props.row.device.id, live.entities.values())
  return [s.main, s.pill?.text, s.small].filter(Boolean).join(' ')
})
const link = computed(() => ({ name: 'device', params: { id: props.row.device.id }, query: props.row.entity ? { tile: props.row.entity.key } : {} }))
const busy = ref(false)

async function run() {
  const e = control.value
  if (!e) return
  busy.value = true
  await command(e.id, e.kind === 'button' ? 'press' : on.value ? 'turn_off' : 'turn_on')
  busy.value = false
}
</script>

<template>
  <div :class="['row', 'home-row', { off: health === 'off' }]">
    <RouterLink :to="link">
      <span :class="['ico', { on }]"><Icon :name="deviceIcon(row.device, main)" /></span>
      <span class="name">{{ row.title }}</span>
      <HealthText v-if="health !== 'ok'" :health="health" />
      <span v-else-if="value" class="val">{{ value }}</span>
      <span v-if="!control || health !== 'ok'" class="chev"><Icon name="next" /></span>
    </RouterLink>
    <template v-if="control && health === 'ok' && !preview">
      <button v-if="control.kind === 'button'" class="btn secondary press" type="button" :disabled="busy" @click="run">{{ t('device.press') }}</button>
      <Toggle v-else :on="on" :label="row.title" :disabled="busy" @toggle="run" />
    </template>
  </div>
</template>
