<script setup lang="ts">
import { computed, ref, useId } from 'vue'
import type { Entity } from '../api/client'
import { command, commandError } from '../commands'
import { t } from '../i18n'
import type { DimmerState } from '../kinds'
import { live } from '../live'
import Icon from './Icon.vue'

const props = defineProps<{ entity: Entity }>()
const slider = useId()
const state = computed(() => props.entity.state as DimmerState | null)
const busy = ref(false)
const disabled = computed(() => busy.value || !live.ready || !props.entity.available || !state.value)
const draft = ref<number>()
const level = computed({
  get: () => draft.value ?? state.value?.brightness ?? 1,
  set: (value: number) => (draft.value = value),
})

async function run(name: 'turn_on' | 'turn_off' | 'set_brightness') {
  if (disabled.value || (name === 'set_brightness' && !state.value?.on)) return
  busy.value = true
  try {
    await command(props.entity.id, name, name === 'set_brightness' ? { brightness: level.value } : {})
  } catch {
    commandError.value = t('common.error')
  } finally {
    busy.value = false
    draft.value = undefined
  }
}
</script>

<template>
  <div class="dimmer">
    <section class="card hero">
      <button
        class="power"
        type="button"
        role="switch"
        :aria-checked="state?.on ?? false"
        :aria-label="entity.name"
        :disabled="disabled"
        @click="run(state?.on ? 'turn_off' : 'turn_on')"
      >
        <Icon name="bulb" size="xl" />
      </button>
      <span :class="['pill', { hot: state?.on }]">{{ state && entity.available ? t(state.on ? 'common.on' : 'common.off') : '–' }}</span>
    </section>
    <section class="card level">
      <label :for="slider">{{ t('dimmer.brightness') }}<output>{{ state && entity.available ? `${level}%` : '–' }}</output></label>
      <div class="vol">
        <Icon name="sun" />
        <input :id="slider" v-model.number="level" type="range" min="1" max="100" :disabled="disabled || !state?.on" @change="run('set_brightness')" />
        <Icon name="sun" size="lg" />
      </div>
    </section>
  </div>
</template>
