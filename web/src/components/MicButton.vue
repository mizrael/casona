<script setup lang="ts">
import { t, type Key } from '../i18n'
import type { Microphone } from '../useMicrophone'
import Icon from './Icon.vue'

defineProps<{ mic: Microphone; label: Key; disabled?: boolean; secondary?: boolean }>()
</script>

<template>
  <button v-if="mic.state === 'granted'" type="button" class="btn block hold" :class="{ secondary }" :disabled="disabled" v-on="mic.press">
    <Icon name="mic" />{{ t(label) }}
  </button>
  <template v-else-if="mic.state === 'prompt' || mic.state === 'denied'">
    <p v-if="mic.state === 'denied'" class="hint">{{ t('voice.hint') }}</p>
    <button type="button" class="btn block" :class="{ secondary: mic.state === 'denied' }" :disabled="disabled || mic.requesting" @click="mic.allow">
      <Icon :name="mic.state === 'denied' ? 'auto' : 'mic'" :class="{ spin: mic.requesting }" />{{ t(mic.state === 'denied' ? 'voice.recheck' : 'voice.allow') }}
    </button>
  </template>
</template>

<style scoped>
.hold { touch-action: none; user-select: none; -webkit-touch-callout: none; }
.hint { text-align: center; color: var(--muted); font-size: 14px; }
</style>
