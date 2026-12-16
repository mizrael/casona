<script setup lang="ts">
import { computed, ref } from 'vue'
import { t } from '../i18n'
import { barValue, duration, localTime, metricBars, type MetricHistory } from '../metricHistory'

const props = defineProps<{ history: MetricHistory; source: string; metric: string; label: string; linked?: boolean }>()
const chart = computed(() => metricBars(props.history, props.source, props.metric))
const count = computed(() => chart.value.bars.length)
const coverage = computed(() => `${chart.value.full}/${count.value}`)
const selected = ref<number>()
const offset = ref(0)
const detail = computed(() => {
  const i = selected.value
  if (i == null || i >= count.value) return ''
  const { history, metric } = props
  const point = chart.value.bars[i]
  const time = localTime(history.start + i * history.step_ms)
  if (!point) return `${time} · ${t('metrics.missing')}`
  const value = barValue(metric, point.value)
  const peak = barValue(metric, point.peak)
  const reading = chart.value.gauge ? t('metrics.meanPeak', { value, peak })
    : metric === 'peak' ? value : t('metrics.sumPeak', { value, peak })
  return `${time} · ${reading} · ${duration(point.covered_ms)} / ${duration(history.step_ms)}`
})

function inspect(event: PointerEvent | KeyboardEvent | FocusEvent, index = 0) {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  const i = 'clientX' in event ? Math.floor((event.clientX - rect.left) / rect.width * count.value) : index
  selected.value = Math.max(0, Math.min(i, count.value - 1))
  offset.value = Math.max(12 - rect.left, Math.min((selected.value + .5) / count.value * rect.width - 100, window.innerWidth - rect.left - 212))
}
</script>

<template>
  <span
    v-if="count" class="metrics-chart" role="img" :tabindex="linked ? undefined : 0"
    :aria-label="`${label} · ${t('metrics.coverage', { n: coverage })} ${detail}`"
    @pointermove="inspect" @pointerdown="inspect" @pointerleave="selected = undefined"
    @focus="inspect($event, count - 1)" @blur="selected = undefined"
    @keydown.left.prevent="inspect($event, (selected ?? count) - 1)"
    @keydown.right.prevent="inspect($event, (selected ?? -1) + 1)" @keydown.esc="selected = undefined"
  >
    <span class="columns" :class="{ gauge: chart.gauge }" :style="{ '--width': `${count <= 30 ? 80 : 88}%` }">
      <span
        v-for="(p, i) in chart.bars" :key="i"
        :class="{ gap: !p, zero: p?.value === 0, partial: p && p.covered_ms < history.step_ms, selected: i === selected }"
        :style="p && chart.max ? { '--height': `${100 * p.value / chart.max}%`, '--peak': chart.gauge ? `${100 * p.peak / chart.max}%` : undefined } : undefined"
      ></span>
    </span>
    <span v-if="chart.full < count" class="coverage" :title="t('metrics.coverage', { n: coverage })"><span>{{ t('metrics.partialBar') }} </span>{{ coverage }}</span>
    <span v-if="detail" class="detail" :style="{ left: `${offset}px` }">{{ detail }}</span>
  </span>
</template>

<style scoped>
.metrics-chart { display: block; position: relative; margin-top: 7px; font-variant-numeric: tabular-nums; }
.columns { display: flex; height: var(--chart-height, 48px); }
.columns > span { flex: 1; position: relative; color: #d28b69; }
.columns > :last-child { color: var(--accent-ink); }
.columns > span::before, .columns > span::after { position: absolute; bottom: 0; left: 50%; transform: translateX(-50%); width: var(--width); }
.columns > span::before { content: ""; height: max(4px, var(--height, 0%)); background: currentColor; border-radius: 2px 2px 0 0; }
.columns > .zero::before { height: 2px; background: #9d958a; }
.columns > .zero:last-child::before { background: currentColor; }
.columns > .gap::before { height: 100%; background: repeating-linear-gradient(-45deg, #f3f0eb 0 3px, #d6ccc0 3px 4px); }
.columns > .partial { background: repeating-linear-gradient(0deg, transparent 0 3px, #b0502a55 3px 4px); }
.columns > .partial::before { background: repeating-linear-gradient(0deg, currentColor 0 2px, var(--accent-soft) 2px 4px); }
.gauge > span:not(.zero, .gap)::after { content: ""; bottom: var(--peak); height: 2px; background: var(--accent-ink); }
.columns > .selected { outline: 1px solid var(--accent-ink); }
.coverage { display: block; text-align: right; font-size: 11px; color: var(--muted); margin-top: 2px; }
.list .coverage > span { display: none; }
.detail { position: absolute; bottom: calc(100% + 6px); z-index: 3; width: 200px; background: var(--ink); color: white; font-size: 13px; font-weight: 600; padding: 8px; border-radius: 10px; text-align: left; line-height: 1.4; pointer-events: none; }
</style>
