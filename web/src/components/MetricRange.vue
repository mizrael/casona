<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { t } from '../i18n'
import { DAY_MS, duration, localInput, localTime, ranges, resolution, validRange, type MetricHistory, type MetricRange } from '../metricHistory'

const props = defineProps<{ selection: MetricRange; history?: MetricHistory | null }>()
const emit = defineEmits<{ select: [selection: MetricRange] }>()
const custom = ref(false)
const start = ref('')
const end = ref('')
const now = ref(Date.now())
const days = ref(30)
const oldest = ref<number | null>()
const cutoff = computed(() => now.value - days.value * DAY_MS)
const since = computed(() => Date.parse(start.value))
const until = computed(() => Date.parse(end.value))
const valid = computed(() => validRange(since.value, until.value, days.value, now.value))

watch(() => props.history, (history) => {
  if (!history) return
  now.value = Date.now()
  days.value = history.days
  oldest.value = history.oldest
}, { immediate: true })

function edit() {
  custom.value = true
  now.value = Date.now()
  const selection = props.selection
  const from = 'range' in selection ? Math.max(cutoff.value + 60_000, now.value - selection.range * 1000) : selection.since
  start.value = localInput(from)
  end.value = localInput('range' in selection ? now.value : selection.until)
}

watch(() => props.selection, (selection) => {
  if ('since' in selection) edit()
  else custom.value = false
}, { immediate: true })

function apply() {
  now.value = Date.now()
  if (valid.value) emit('select', { since: since.value, until: until.value })
}
</script>

<template>
  <div class="seg small ranges" role="group" :aria-label="t('metrics.range')">
    <button
      v-for="range in ranges" :key="range" type="button"
      :aria-pressed="!custom && 'range' in selection && selection.range === range"
      @click="custom = false; emit('select', { range })"
    >
      {{ duration(range * 1000) }}
    </button>
    <button type="button" :aria-pressed="custom" @click="edit">{{ t('metrics.custom') }}</button>
  </div>
  <form v-if="custom" @submit.prevent="apply">
    <div class="dates">
      <label class="field">{{ t('metrics.start') }}
        <input v-model="start" type="datetime-local" required :min="localInput(cutoff)" :max="localInput(now)">
      </label>
      <label class="field">{{ t('metrics.end') }}
        <input v-model="end" type="datetime-local" required :min="localInput(cutoff)" :max="localInput(now)">
      </label>
    </div>
    <div class="bounds">
      <span>{{ t(oldest == null ? 'storage.retention' : 'metrics.available') }}: {{ localTime(oldest ?? cutoff) }} – {{ localTime(now) }}</span>
      <button type="submit" class="btn" :disabled="!valid">{{ t('metrics.apply') }}</button>
    </div>
    <span v-if="!valid" class="error" role="alert">{{ t('metrics.invalidRange') }}</span>
  </form>
  <div v-if="history" class="scale">
    <b>{{ localTime(history.start, custom || history.end - history.start >= DAY_MS) }} – {{ localTime(history.end, custom || history.end - history.start >= DAY_MS) }} · {{ resolution(history) }}</b>
    <span class="key"><i></i>{{ t('metrics.missing') }}<i class="partial"></i>{{ t('metrics.partialBar') }}<i class="zero"></i>0<i class="latest"></i>{{ t('metrics.latest') }}</span>
  </div>
</template>

<style scoped>
.ranges { gap: 3px; }
.ranges button { white-space: nowrap; padding: 0 5px; font-size: clamp(12px, 3.6vw, 15px); }
.dates { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 190px), 1fr)); gap: 8px; margin-top: 12px; }
.field { font-size: 14px; font-weight: 700; min-width: 0; margin: 0; }
.field input { padding: 0 8px; font-size: 15px; min-height: 44px; min-width: 0; }
.bounds, .scale, .key { display: flex; gap: 6px; align-items: center; justify-content: space-between; font-weight: 600; color: var(--muted); font-size: 12px; }
.bounds { margin-top: 8px; }
.bounds .btn { min-height: 44px; padding: 0 14px; font-size: 14px; }
.scale { flex-wrap: wrap; margin: 12px 2px; }
.scale b { color: var(--ink); }
.key i { width: 11px; height: 13px; border-radius: 2px; background: repeating-linear-gradient(-45deg, #f3f0eb 0 3px, #b8afa4 3px 4px); }
.key .partial { background: repeating-linear-gradient(0deg, #d28b69 0 2px, var(--accent-soft) 2px 4px); }
.key .zero { height: 2px; background: #9d958a; }
.key .latest { background: var(--accent-ink); }
</style>
