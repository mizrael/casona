<script setup lang="ts">
import { LIMIT } from '../microphone'
import type { Microphone } from '../useMicrophone'

defineProps<{ mic: Microphone }>()
</script>

<template>
  <div class="meter" aria-hidden="true"><span v-for="(level, i) in mic.levels" :key="i" :style="{ height: `${6 + Math.min(34, level * 100)}px` }"></span></div>
  <slot />
  <div class="timer" role="timer">0:{{ String(mic.seconds).padStart(2, '0') }} / 0:{{ LIMIT }}</div>
</template>

<style scoped>
.meter { display: flex; gap: 4px; align-items: center; justify-content: center; min-height: 48px; }
.meter span { width: 6px; border-radius: 99px; background: #a3251a; }
.timer { padding-top: 12px; text-align: center; font-weight: 800; font-variant-numeric: tabular-nums; color: var(--muted); }
</style>
