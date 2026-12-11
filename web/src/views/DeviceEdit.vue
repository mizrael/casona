<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import { live } from '../live'
import { roomIcon } from '../rooms'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.id))
const device = computed(() => live.devices.get(id.value))
const rooms = computed(() => [...new Set([...live.devices.values()].map((d) => d.room).filter((r): r is string => !!r))].sort())
const name = ref('')
const room = ref('')
const error = ref('')
const busy = ref(false)

watch(
  device,
  (d) => {
    if (d && !name.value) {
      name.value = d.name
      room.value = d.room ?? ''
    }
  },
  { immediate: true },
)

async function save() {
  busy.value = true
  const { error: e, response } = await api.PATCH('/devices/{id}', {
    params: { path: { id: id.value } },
    body: {
      ...(name.value !== device.value?.name ? { name: name.value } : {}),
      ...(room.value !== (device.value?.room ?? '') ? { room: room.value } : {}),
    },
  })
  busy.value = false
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  router.back()
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <button class="icon-btn" type="button" aria-label="Close" @click="router.back()"><Icon name="x" /></button>
      <h1>{{ device?.name ?? '' }}</h1>
    </header>
    <form v-if="device" @submit.prevent="save">
      <div class="field">
        <label for="name"><Icon name="edit" />Name</label>
        <input id="name" v-model="name" maxlength="64" required autocomplete="off" />
      </div>
      <div class="field">
        <label for="room"><Icon name="house" />Room</label>
        <input id="room" v-model="room" maxlength="64" list="rooms" autocomplete="off" />
        <datalist id="rooms"><option v-for="r in rooms" :key="r" :value="r" /></datalist>
      </div>
      <div v-if="rooms.length" class="rooms-pick" role="group" aria-label="Rooms">
        <button v-for="r in rooms.slice(0, 4)" :key="r" type="button" :aria-pressed="room === r" @click="room = r">
          <Icon :name="roomIcon(r)" />{{ r }}
        </button>
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />Save</button></div>
    </form>
  </main>
</template>
