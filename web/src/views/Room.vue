<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRoute } from 'vue-router'
import Icon from '../components/Icon.vue'
import Toggle from '../components/Toggle.vue'
import { command, commandError } from '../commands'
import { live } from '../live'
import { entityIcon, formatState, isOn, number } from '../kinds'
import { groupRooms, roomColor, roomIcon } from '../rooms'

const route = useRoute()
const key = computed(() => (typeof route.params.name === 'string' ? route.params.name : ''))
const room = computed(() => {
  const devices = [...live.devices.values()].filter((d) => (d.room ?? '') === key.value)
  const ids = new Set(devices.map((d) => d.id))
  return groupRooms(devices, [...live.entities.values()].filter((e) => ids.has(e.device)))[0]
})
const title = computed(() => room.value?.name ?? (key.value || 'Other'))
const deviceName = (id: string) => live.devices.get(id)?.name ?? ''
const busy = ref(new Set<string>())

async function toggle(id: string, on: boolean) {
  busy.value.add(id)
  await command(id, on ? 'turn_off' : 'turn_on')
  busy.value.delete(id)
}
</script>

<template>
  <main class="app narrow">
    <header :class="['top', 'room-head', roomColor(room?.name ?? null)]">
      <RouterLink class="icon-btn" to="/" aria-label="Back"><Icon name="back" /></RouterLink>
      <h1><Icon :name="roomIcon(room?.name ?? null)" />{{ title }}</h1>
      <span v-if="room?.temperature" class="big">{{ number(room.temperature.state) }}°</span>
    </header>
    <p class="error" role="alert">{{ commandError }}</p>
    <section v-if="room" class="card">
      <div v-for="e in room.entities" :key="e.id" :class="['row', { 'off-line': !e.available }]">
        <RouterLink :to="{ name: 'entity', params: { id: e.id } }">
          <span :class="['ico', { on: isOn(e) }]"><Icon :name="entityIcon(e)" /></span>
          <span class="name">{{ e.name }}<small v-if="room.devices.length > 1">{{ deviceName(e.device) }}</small></span>
          <span v-if="e.kind !== 'switch'" class="val">{{ formatState(e) }}</span>
        </RouterLink>
        <Toggle
          v-if="e.kind === 'switch'"
          :on="e.state === true"
          :label="e.name"
          :disabled="!e.available || busy.has(e.id)"
          @toggle="toggle(e.id, e.state === true)"
        />
      </div>
    </section>
    <div v-else-if="live.ready" class="empty" role="img" aria-label="Empty"><Icon name="plug" /></div>
  </main>
</template>
