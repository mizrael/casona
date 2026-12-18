<script setup lang="ts">
import { ref } from 'vue'
import { api, errorText, type Room, type RoomIcon } from '../api/client'
import { t } from '../i18n'
import { layout, loadLayout } from '../layout'
import { ICON_ORDER, ROOM_ICONS, ROOM_ICON_LABELS } from '../rooms'
import { live } from '../live'
import ConfirmButton from './ConfirmButton.vue'
import Icon from './Icon.vue'

const props = defineProps<{ room?: Room }>()
const emit = defineEmits<{ saved: [Room]; deleted: [] }>()
const name = ref(props.room?.name ?? '')
const icon = ref<RoomIcon>(props.room?.icon ?? 'other')
const error = ref('')
const busy = ref(false)
const count = props.room ? [...live.devices.values()].filter((d) => d.room === props.room?.id).length : 0

async function save() {
  busy.value = true
  error.value = ''
  const result = props.room
    ? await api.PATCH('/rooms/{id}', { params: { path: { id: props.room.id } }, body: { name: name.value, icon: icon.value } })
    : await api.POST('/rooms', { body: { name: name.value, icon: icon.value } })
  busy.value = false
  if (!result.data) {
    error.value = errorText(result.error)
    return
  }
  const saved = result.data
  const i = layout.rooms.findIndex((r) => r.id === saved.id)
  if (i >= 0) layout.rooms[i] = saved
  else layout.rooms.push(saved)
  void loadLayout()
  emit('saved', saved)
}

async function remove() {
  if (!props.room) return
  const { response, error: e } = await api.DELETE('/rooms/{id}', { params: { path: { id: props.room.id } } })
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  layout.rooms = layout.rooms.filter((r) => r.id !== props.room?.id)
  void loadLayout()
  emit('deleted')
}
</script>

<template>
  <form @submit.prevent="save">
    <div class="field">
      <label for="room-name"><Icon name="edit" />{{ t('common.name') }}</label>
      <input id="room-name" v-model="name" maxlength="64" required autocomplete="off" />
    </div>
    <div class="icongrid" role="group" :aria-label="t('common.icon')">
      <button
        v-for="i in ICON_ORDER"
        :key="i"
        type="button"
        :aria-pressed="icon === i"
        :aria-label="t(ROOM_ICON_LABELS[i])"
        @click="icon = i"
      >
        <Icon :name="ROOM_ICONS[i]" size="lg" />
      </button>
    </div>
    <p class="error" role="alert">{{ error }}</p>
    <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />{{ t('common.save') }}</button></div>
  </form>
  <div v-if="room" class="center room-delete">
    <ConfirmButton big :label="t('common.delete')" :title="t('confirm.delete', { name: room.name })" :confirm="t('common.delete')" @confirm="remove">
      <p v-if="count">{{ t(count === 1 ? 'confirm.room.one' : 'confirm.room.other', { n: count }) }}</p>
    </ConfirmButton>
  </div>
</template>
