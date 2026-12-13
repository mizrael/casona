<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Room } from '../api/client'
import Icon from '../components/Icon.vue'
import RoomChips from '../components/RoomChips.vue'
import RoomForm from '../components/RoomForm.vue'
import { t } from '../i18n'
import { layout } from '../layout'
import { live } from '../live'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.id))
const device = computed(() => live.devices.get(id.value))
const name = ref('')
const room = ref<number | null>(null)
const adding = ref(false)
const error = ref('')
const busy = ref(false)
let filled = false

watch(
  device,
  (d) => {
    if (d && !filled) {
      filled = true
      name.value = d.name
      room.value = d.room ?? null
    }
  },
  { immediate: true },
)

function added(r: Room) {
  room.value = r.id
  adding.value = false
}

function close() {
  router.replace({ name: 'device', params: { id: id.value } })
}

async function save() {
  busy.value = true
  const { error: e, response } = await api.PATCH('/devices/{id}', {
    params: { path: { id: id.value } },
    body: {
      ...(name.value !== device.value?.name ? { name: name.value } : {}),
      ...(room.value !== (device.value?.room ?? null) ? { room: room.value } : {}),
    },
  })
  busy.value = false
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  close()
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <button v-if="adding" class="icon-btn" type="button" :aria-label="t('common.close')" @click="adding = false"><Icon name="x" /></button>
      <button v-else class="icon-btn" type="button" :aria-label="t('common.close')" @click="close"><Icon name="x" /></button>
      <h1 v-if="adding"><Icon name="plus" /><span class="sr">{{ t('title.newRoom') }}</span></h1>
      <h1 v-else><Icon name="edit" /><span class="sr">{{ t('common.edit') }}</span></h1>
    </header>
    <RoomForm v-if="adding" @saved="added" />
    <form v-else-if="device" @submit.prevent="save">
      <div class="field">
        <label for="name"><Icon name="edit" />{{ t('common.name') }}</label>
        <input id="name" v-model="name" maxlength="64" required autocomplete="off" />
      </div>
      <div class="field">
        <span class="field-label"><Icon name="house" />{{ t('common.room') }}</span>
        <RoomChips v-model="room" :rooms="layout.rooms" @new="adding = true" />
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />{{ t('common.save') }}</button></div>
    </form>
  </main>
</template>
