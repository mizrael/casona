<script setup lang="ts">
import { computed } from 'vue'
import type { Entity } from '../api/client'
import { numericPoints, useHistory } from '../history'
import { current, formatState, shortUnit, tileIcon } from '../kinds'
import Chart from './Chart.vue'
import Icon from './Icon.vue'

const props = defineProps<{ entities: Entity[] }>()
const ids = computed(() => props.entities.map((e) => e.id))
const history = useHistory(() => ids.value)
const COLORS = ['', 'cool', 'ok']
const series = computed(() =>
  props.entities.map((e) => ({
    label: e.name,
    unit: e.kind === 'thermostat' ? '°' : shortUnit(e.unit),
    points: numericPoints(history.changesOf(e.id), e.kind === 'thermostat' ? (s) => current({ ...e, state: s }) : undefined),
  })),
)
</script>

<template>
  <div class="legend">
    <span v-for="(e, i) in entities" :key="e.id" :class="['pill', COLORS[i]]" :aria-label="`${e.name} ${formatState(e)}`"><Icon :name="tileIcon(e)" />{{ formatState(e) }}</span>
  </div>
  <Chart :series="series" :now="history.now.value" />
</template>
