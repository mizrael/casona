<script setup lang="ts">
import { computed } from 'vue'
import Icon from '../components/Icon.vue'
import { live } from '../live'
import { groupRooms, roomColor, roomIcon } from '../rooms'
import { number } from '../kinds'
import { isAdmin, logout } from '../session'
import { useRouter } from 'vue-router'

const router = useRouter()
const rooms = computed(() => groupRooms(live.devices.values(), live.entities.values()))

function aria(name: string, temperature: number | null, on: number) {
  return [name, temperature !== null ? `${number(temperature)}°` : '', on ? `${on} on` : ''].filter(Boolean).join(', ')
}

async function signOut() {
  await logout()
  router.replace({ name: 'login' })
}
</script>

<template>
  <main class="app">
    <header class="top">
      <h1>Home</h1>
      <button v-if="!isAdmin()" class="icon-btn" type="button" aria-label="Sign out" @click="signOut"><Icon name="logout" /></button>
    </header>
    <div v-if="!live.ready" class="empty" role="status" aria-label="Loading"><Icon name="wifi" /></div>
    <div v-else-if="rooms.length === 0" class="empty" role="img" aria-label="No devices"><Icon name="plug" /></div>
    <div v-else class="roomgrid">
      <RouterLink
        v-for="r in rooms"
        :key="r.key"
        :to="{ name: 'room', params: { name: r.key } }"
        :class="['room', roomColor(r.name)]"
        :aria-label="aria(r.name ?? 'Other', r.temperature ? (r.temperature.state as number) : null, r.on)"
      >
        <Icon :name="roomIcon(r.name)" />
        <span>
          <b>{{ r.temperature ? `${number(r.temperature.state)}°` : '\u00a0' }}</b>
          <span class="st"><span v-if="r.on"><Icon name="power" />{{ r.on }}</span></span>
          <span class="nm">{{ r.name ?? 'Other' }}</span>
        </span>
      </RouterLink>
    </div>
  </main>
</template>
