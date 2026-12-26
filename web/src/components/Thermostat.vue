<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import type { Entity } from '../api/client'
import { command } from '../commands'
import { t, type Key } from '../i18n'
import { MODE_ICONS, MODE_LABELS, number, shownSetpoints, supportedModes, type Mode, type Setpoint, type Thermostat } from '../kinds'
import Icon from './Icon.vue'
import Stepper from './Stepper.vue'

const props = defineProps<{ entity: Entity; compact?: boolean; hero?: boolean }>()
const state = computed(() => props.entity.state as Thermostat | null)
const unit = computed(() => state.value?.unit ?? '°C')
const mode = computed<Mode>(() => state.value?.mode ?? 'off')
const modes = computed(() => supportedModes(props.entity))
const shown = computed(() => shownSetpoints(mode.value, modes.value))
const draft = ref<Record<Setpoint, number>>({ heat: 20, cool: 24 })
let timer: ReturnType<typeof setTimeout> | undefined
let editing = false
const dirty = new Set<Setpoint>()

const step = computed(() => (unit.value === '°F' ? 1 : 0.5))

function sync(s: Thermostat | null) {
  if (editing || !s) return
  if (typeof s.heat_setpoint === 'number') draft.value.heat = s.heat_setpoint
  if (typeof s.cool_setpoint === 'number') draft.value.cool = s.cool_setpoint
}

watch(state, sync, { immediate: true })

function setpoint(which: Setpoint, value: number) {
  draft.value[which] = value
  dirty.add(which)
  editing = true
  clearTimeout(timer)
  timer = setTimeout(async () => {
    const data = Object.fromEntries([...dirty].map((s) => [s, draft.value[s]]))
    dirty.clear()
    await command(props.entity.id, 'set_setpoints', data)
    if (dirty.size) return
    editing = false
    sync(state.value)
  }, 800)
}

onBeforeUnmount(() => clearTimeout(timer))

const COLORS: Record<Setpoint, string> = { heat: 'var(--heat)', cool: 'var(--cool)' }
const LABELS: Record<Setpoint, Key> = { heat: 'thermostat.heatTo', cool: 'thermostat.coolTo' }
</script>

<template>
  <section :class="hero ? 'tstat-hero' : compact ? 'tstat' : 'card hero'" :aria-label="t('thermostat.title')">
    <div :class="compact || hero ? 'big' : 'now'">{{ number(state?.current) }}<small v-if="!hero">{{ unit }}</small><template v-else>°</template></div>
    <span v-if="hero && !shown.length" class="target">{{ t(MODE_LABELS[mode]) }}</span>
    <div v-for="s in shown" :key="s" class="setpoint">
      <span :class="['target', s]">{{ t(LABELS[s]) }}</span>
      <Stepper :model-value="draft[s]" :step="step" unit="°" :label="t(LABELS[s])" :color="COLORS[s]" @update:model-value="setpoint(s, $event)" />
    </div>
    <div v-if="!hero" class="seg mode" role="group" :aria-label="t('thermostat.mode')">
      <button
        v-for="m in modes"
        :key="m"
        type="button"
        :aria-pressed="mode === m"
        :disabled="!entity.available"
        @click="command(entity.id, 'set_mode', { mode: m })"
      >
        <Icon :name="MODE_ICONS[m]" />{{ t(MODE_LABELS[m]) }}
      </button>
    </div>
  </section>
</template>
