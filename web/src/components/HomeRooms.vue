<script setup lang="ts">
import { computed } from 'vue'
import type { Widget } from '../api/client'
import type { Metrics } from '../metrics'
import { layout } from '../layout'
import { live } from '../live'
import { homeLayout } from '../widgets'
import CameraView from './CameraView.vue'
import HomeRow from './HomeRow.vue'
import Thermostat from './Thermostat.vue'
import WidgetView from './WidgetView.vue'

const props = defineProps<{ widgets: Widget[]; metrics?: Metrics }>()
const home = computed(() => homeLayout(props.widgets, { devices: live.devices, entities: live.entities, rooms: layout.rooms }))
</script>

<template>
  <section v-if="home.hero" :class="['home-hero', { 'off-line': !home.hero.entity.available }]">
    <RouterLink class="hero-name" :to="{ name: 'device', params: { id: home.hero.device.id } }">{{ home.hero.device.name }}</RouterLink>
    <Thermostat :key="home.hero.entity.id" :entity="home.hero.entity" hero />
  </section>
  <div class="home-rooms">
    <section v-for="s in home.sections" :key="s.key" class="card list" :aria-label="s.title">
      <h2>{{ s.title }}</h2>
      <HomeRow v-for="r in s.rows" :key="`${r.device.id}:${r.entity?.id ?? ''}`" :row="r" />
      <CameraView v-for="c in s.cameras" :key="c.entity" :entity="c.entity" :manual="c.manual" />
    </section>
  </div>
  <div v-if="home.cards.length" class="widgets home-cards">
    <WidgetView v-for="w in home.cards" :key="w.id" :widget="w" :metrics="w.metric ? metrics : undefined" />
  </div>
</template>
