<script setup lang="ts">
import { computed, ref } from 'vue'
import type { Entity } from '../api/client'
import { command, commandError } from '../commands'
import { t } from '../i18n'
import type { MediaPlayer } from '../kinds'
import { live } from '../live'
import Icon from './Icon.vue'

const props = defineProps<{ entity: Entity }>()
const state = computed(() => props.entity.state as MediaPlayer | null)
const playing = computed(() => state.value?.status === 'playing')
const busy = ref(false)
const disabled = computed(() => busy.value || !live.ready || !props.entity.available || !state.value)
const draft = ref<number>()
const volume = computed({
  get: () => draft.value ?? state.value?.volume ?? 10,
  set: (value: number) => (draft.value = value),
})

async function run(name: 'play' | 'stop' | 'set_volume', data = {}) {
  if (disabled.value) return
  busy.value = true
  try {
    await command(props.entity.id, name, data)
  } catch {
    commandError.value = t('common.error')
  } finally {
    busy.value = false
    draft.value = undefined
  }
}
</script>

<template>
  <div class="device radio">
    <section class="card hero" :aria-label="entity.name">
      <button
        class="power"
        type="button"
        role="switch"
        :aria-checked="playing"
        :aria-label="t(playing ? 'radio.stop' : 'radio.play')"
        :disabled="disabled || (!playing && !entity.sources?.length)"
        @click="run(playing ? 'stop' : 'play')"
      >
        <Icon :name="playing ? 'stop' : 'play'" size="xl" />
      </button>
      <p class="np" :class="{ muted: !playing }">{{ state?.source ?? entity.name }}<small v-if="playing && state?.title">{{ state.title }}</small></p>
    </section>
    <div>
      <section v-if="entity.sources?.length" class="card stations">
        <h3><Icon name="music" />{{ t('radio.station') }}</h3>
        <div class="chipset" role="group" :aria-label="t('radio.station')">
          <button v-for="source in entity.sources" :key="source" type="button" :aria-pressed="state?.source === source" :disabled="disabled" @click="run('play', { source })">
            <Icon name="music" />{{ source }}
          </button>
        </div>
      </section>
      <section class="card">
        <h3><Icon name="wave" />{{ t('radio.volume') }}</h3>
        <div class="vol">
          <Icon name="minus" />
          <input v-model.number="volume" type="range" min="10" max="100" step="10" :aria-label="t('radio.volume')" :disabled="disabled" @change="run('set_volume', { volume })" />
          <Icon name="plus" />
          <output>{{ state ? `${volume}%` : '–' }}</output>
        </div>
      </section>
    </div>
  </div>
</template>
