<script setup lang="ts">
import { computed } from 'vue'
import { chart, type Point } from '../history'
import { number } from '../kinds'
import Icon from './Icon.vue'

const props = defineProps<{ points: Point[]; unit: string; label: string; now: number }>()
const geometry = computed(() => chart(props.points, props.now))
const summary = computed(() =>
  geometry.value ? `${props.label}: low ${number(geometry.value.min)}${props.unit}, high ${number(geometry.value.max)}${props.unit}` : props.label,
)
</script>

<template>
  <div v-if="geometry">
    <svg class="chart" viewBox="0 0 600 130" preserveAspectRatio="none" role="img" :aria-label="summary">
      <polygon class="area" :points="geometry.area" />
      <polyline class="line" :points="geometry.line" />
    </svg>
    <div class="split minmax">
      <span class="pill"><Icon name="minus" />{{ number(geometry.min) }}{{ unit }}</span>
      <span class="pill"><Icon name="plus" />{{ number(geometry.max) }}{{ unit }}</span>
    </div>
  </div>
  <div v-else class="empty small" role="img" :aria-label="label"><Icon name="chart" /></div>
</template>
