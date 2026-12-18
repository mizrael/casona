<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Device, type Room } from '../api/client'
import Icon from '../components/Icon.vue'
import RemoveConnection from '../components/RemoveConnection.vue'
import RoomChips from '../components/RoomChips.vue'
import RoomForm from '../components/RoomForm.vue'
import Seg from '../components/Seg.vue'
import { DEVICE_ICONS, DISPLAY_TYPES, deviceDraft, deviceIcon, devicePatch, displayType, onBattery } from '../devices'
import { t } from '../i18n'
import { deviceEntities } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { useInventory } from '../inventory'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.id))
const device = computed(() => live.devices.get(id.value))
const entities = computed(() => deviceEntities(id.value, live.entities.values()))
const first = computed(() => entities.value[0])
const camera = computed(() => entities.value.some((e) => e.kind === 'camera'))
const battery = computed(() => !!device.value && onBattery(device.value, entities.value))
const previews = computed(() => [
  { value: null, label: t('common.off') },
  { value: 15, label: '15 min' },
  { value: 60, label: '1 h' },
  { value: 180, label: '3 h' },
])
const streamModes = computed(() => [
  { value: false, label: t('camera.onDemand'), icon: 'play' as const },
  { value: true, label: t('camera.alwaysOn'), icon: 'clock' as const },
])
const autoType = computed(() => displayType({ ...device.value, display_type: null }, first.value))
const appearance = computed(() => ({ ...device.value, ...draft.value }))
const { entries } = useInventory()
const entryTitle = computed(() => entries.value.find((e) => e.id === device.value?.entry)?.title ?? device.value?.name ?? '')
const draft = ref<ReturnType<typeof deviceDraft>>()
let initial: Device | undefined
const adding = ref(false)
const error = ref('')
const busy = ref(false)

watch(
  device,
  (d) => {
    if (d && d.id !== initial?.id) {
      initial = d
      draft.value = deviceDraft(d)
      adding.value = false
      error.value = ''
    }
  },
  { immediate: true },
)

function added(r: Room) {
  if (draft.value) draft.value.room = r.id
  adding.value = false
}

function close() {
  if (router.options.history.state.fromDevice) router.back()
  else router.replace({ name: 'device', params: { id: id.value } })
}

async function save() {
  if (!initial || !draft.value || busy.value) return
  const body = devicePatch(initial, draft.value)
  if (!Object.keys(body).length) return close()
  busy.value = true
  error.value = ''
  const editing = route.fullPath
  try {
    const { error: e, response } = await api.PATCH('/devices/{id}', {
      params: { path: { id: initial.id } },
      body,
    })
    if (route.fullPath !== editing) return
    if (!response.ok) error.value = errorText(e)
    else close()
  } catch (e) {
    if (route.fullPath === editing) error.value = errorText(e)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <button class="icon-btn" type="button" :disabled="busy" :aria-label="t('common.close')" @click="adding ? adding = false : close()"><Icon name="x" /></button>
      <h1>{{ t(adding ? 'title.newRoom' : 'title.editDevice') }}</h1>
      <span v-if="draft && device && !adding" class="ico on device-preview"><Icon :name="deviceIcon(appearance, first)" /></span>
    </header>
    <RoomForm v-if="adding" @saved="added" />
    <form v-else-if="device && draft" @submit.prevent="save">
      <div class="field">
        <label for="name"><Icon name="edit" />{{ t('common.name') }}</label>
        <input id="name" v-model="draft.name" autocomplete="off" />
      </div>
      <div class="field">
        <span class="field-label"><Icon name="house" />{{ t('common.room') }}</span>
        <RoomChips v-model="draft.room" :rooms="layout.rooms" show-none @new="adding = true" />
      </div>
      <div v-if="camera" class="field">
        <span class="field-label"><Icon name="video" />{{ t('camera.live') }}</span>
        <Seg v-model="draft.always_on" :options="streamModes" :label="t('camera.live')" small />
        <p v-if="draft.always_on && battery" class="note"><Icon name="warn" />{{ t('camera.drains') }}</p>
      </div>
      <div v-if="camera && battery && !draft.always_on" class="field">
        <span class="field-label"><Icon name="clock" />{{ t('camera.preview') }}</span>
        <Seg v-model="draft.snapshot_minutes" :options="previews" :label="t('camera.preview')" small />
        <p v-if="draft.snapshot_minutes" class="note"><Icon name="warn" />{{ t('camera.previewWakes') }}</p>
      </div>
      <div class="field">
        <label for="display-type"><Icon name="devices" />{{ t('device.type') }}</label>
        <select id="display-type" v-model="draft.display_type">
          <option :value="null">{{ t('modes.auto') }}{{ autoType ? ` · ${autoType}` : '' }}</option>
          <option v-for="(label, type) in DISPLAY_TYPES" :key="type" :value="type">{{ t(label) }}</option>
        </select>
      </div>
      <div class="field">
        <span class="field-label"><Icon name="star" />{{ t('common.icon') }}</span>
        <div class="icongrid device-icons" role="group" :aria-label="t('common.icon')">
          <button type="button" :aria-pressed="draft.icon === null" @click="draft.icon = null">
            <Icon :name="deviceIcon({ ...appearance, icon: null }, first)" size="lg" />{{ t('modes.auto') }}
          </button>
          <button v-for="(label, icon) in DEVICE_ICONS" :key="icon" type="button" :aria-label="t(label)" :aria-pressed="draft.icon === icon" @click="draft.icon = icon">
            <Icon :name="icon" size="lg" />
          </button>
        </div>
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <RemoveConnection :entry="device.entry" :title="entryTitle" @removed="router.replace({ name: 'devices' })" @failed="error = $event" />
        <button class="btn block" :disabled="busy"><Icon name="check" />{{ t('common.save') }}</button>
      </div>
    </form>
    <div v-else-if="live.ready" class="empty" role="img" :aria-label="t('common.notFound')"><Icon name="x" /></div>
  </main>
</template>
