<script setup lang="ts">
import { computed } from 'vue'
import { DAY, chart, type Point } from '../history'
import { t } from '../i18n'
import { number } from '../kinds'
import Icon from './Icon.vue'

export interface Series {
  points: Point[]
  unit: string
  label: string
}

const props = defineProps<{ series: Series[]; now: number }>()
const from = computed(() => {
  const firsts = props.series.filter((s) => s.points.length > 1).map((s) => s.points[0].t)
  return firsts.length ? Math.max(props.now - DAY, Math.min(...firsts)) : undefined
})
const lines = computed(() => props.series.map((s) => ({ s, g: chart(s.points, props.now, 600, 130, DAY, from.value) })).filter((x) => x.g))
const single = computed(() => (props.series.length === 1 ? lines.value[0]?.g : undefined))
const summary = computed(() =>
  lines.value.map(({ s, g }) => t('chart.summary', { label: s.label, min: `${number(g!.min)}${s.unit}`, max: `${number(g!.max)}${s.unit}` })).join('; ') ||
  props.series.map((s) => s.label).join(', '),
)
</script>

<template>
  <div v-if="lines.length">
    <svg class="chart" viewBox="0 0 600 130" preserveAspectRatio="none" role="img" :aria-label="summary">
      <polygon v-if="single" class="area" :points="single.area" />
      <polyline v-for="(l, i) in lines" :key="l.s.label + i" :class="['line', `l${series.indexOf(l.s) + 1}`]" :points="l.g!.line" />
    </svg>
    <div v-if="single" class="split minmax">
      <span class="pill"><Icon name="minus" />{{ number(single.min) }}{{ series[0].unit }}</span>
      <span class="pill"><Icon name="plus" />{{ number(single.max) }}{{ series[0].unit }}</span>
    </div>
  </div>
  <div v-else class="empty small" role="img" :aria-label="summary"><Icon name="chart" /></div>
</template>
