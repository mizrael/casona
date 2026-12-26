<script setup lang="ts">
import { computed } from 'vue'
import type { Entity } from '../api/client'
import { numericPoints, useHistory } from '../history'
import { current, formatState, shortUnit } from '../kinds'
import { live } from '../live'
import Chart from './Chart.vue'

const props = defineProps<{ entities: Entity[] }>()
const ids = computed(() => props.entities.map((e) => e.id))
const history = useHistory(() => ids.value)
const COLORS = ['l1', 'l2', 'l3']
const label = (e: Entity) => (props.entities.length > 1 ? (live.devices.get(e.device)?.name ?? e.name) : e.name)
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
    <span v-for="(e, i) in entities" :key="e.id" :class="COLORS[i]"><i></i>{{ label(e) }} {{ formatState(e) }}</span>
  </div>
  <Chart :series="series" :now="history.now.value" />
</template>
