<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, type Entity, type PluginInfo } from '../api/client'
import EntityMain from '../components/EntityMain.vue'
import Icon from '../components/Icon.vue'
import Toggle from '../components/Toggle.vue'
import { commandError } from '../commands'
import { deviceIcon, displayType } from '../devices'
import { clock, useHistory } from '../history'
import { t } from '../i18n'
import { PRIMARY, deviceEntities, formatState, tileIcon } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { roomIcon, roomOf } from '../rooms'
import { pluginTitle } from '../integrations'
import { isAdmin } from '../session'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.id))
const device = computed(() => live.devices.get(id.value))
usePageTitle(() => device.value?.name)
const room = computed(() => roomOf(layout.rooms, device.value))
const entities = computed(() => deviceEntities(id.value, live.entities.values()))
const type = computed(() => displayType(device.value ?? {}, entities.value[0]))
const picked = ref('')
const selected = computed(() => entities.value.find((e) => e.key === picked.value) ?? entities.value[0])
const buttons = computed(() => entities.value.filter((e) => e.kind === 'button').slice(0, 2).map((e) => e.id))
const ids = computed(() => [...new Set([selected.value?.id, ...buttons.value].filter((x): x is string => !!x))])
const history = useHistory(() => ids.value)

watch(
  () => [id.value, route.query.tile],
  () => (picked.value = typeof route.query.tile === 'string' ? route.query.tile : ''),
  { immediate: true },
)

function tileText(e: Entity): string {
  if (e.kind === 'camera') return ''
  if (e.kind === 'button') {
    const last = history.eventsOf(e.id).filter((x) => x.type === 'command.sent').at(-1)
    return last ? clock(last.time) : ''
  }
  return formatState(e)
}

function pick(e: Entity) {
  picked.value = e.key
  router.replace({ query: { ...route.query, tile: e.key } })
}

const plugins = ref<PluginInfo[]>([])
const plugin = computed(() => plugins.value.find((p) => p.id === device.value?.plugin))
const pluginOff = computed(() => plugin.value?.enabled === false)
const switching = ref(false)

onMounted(async () => {
  if (isAdmin()) plugins.value = (await api.GET('/plugins')).data ?? []
})

async function toggle() {
  if (!device.value) return
  switching.value = true
  await api.PATCH('/devices/{id}', { params: { path: { id: id.value } }, body: { enabled: !device.value.enabled } })
  switching.value = false
}

function back() {
  if (window.history.state?.back) router.back()
  else router.push('/')
}
</script>

<template>
  <main class="app" :class="{ narrow: selected?.kind !== 'media_player' }">
    <header class="top device-header">
      <button class="icon-btn" type="button" :aria-label="t('common.back')" @click="back"><Icon name="back" /></button>
      <div v-if="device" class="name">
        <h1><Icon :name="deviceIcon(device, entities[0])" />{{ device.name }}</h1>
        <small class="where"><Icon v-if="room" :name="roomIcon(room)" />{{ room?.name ?? t('rooms.none') }}<template v-if="type"> · {{ type }}</template></small>
      </div>
      <div v-if="device && isAdmin()" class="device-switch">
        <RouterLink v-if="pluginOff" :class="['mono', device.plugin]" :to="{ name: 'integration', params: { id: device.plugin } }" :aria-label="pluginTitle(device.plugin)">
          {{ pluginTitle(device.plugin).charAt(0) }}
        </RouterLink>
        <Toggle :on="device.enabled" :label="device.name" :disabled="pluginOff || switching" @toggle="toggle" />
      </div>
      <RouterLink v-if="device && isAdmin()" class="edit-device" :to="{ name: 'device-edit', params: { id }, state: { fromDevice: true } }">
        <Icon name="edit" />{{ t('title.editDevice') }}
      </RouterLink>
    </header>
    <p class="error" role="alert">{{ commandError }}</p>
    <section v-if="device && !device.enabled" class="card off-blank" role="img" :aria-label="t('common.off')"><Icon name="power" size="xl" /></section>
    <template v-else-if="device && selected">
      <div v-if="entities.length > 1" class="reads" role="group" :aria-label="t('device.show')">
        <button
          v-for="e in entities"
          :key="e.id"
          type="button"
          :aria-pressed="e.id === selected.id"
          :aria-label="`${e.name} ${tileText(e)}`"
          @click="pick(e)"
        >
          <Icon :name="tileIcon(e)" />{{ tileText(e) }}
        </button>
      </div>
      <EntityMain
        :key="selected.id"
        :entity="selected"
        :control="PRIMARY.includes(selected.kind)"
        :changes="history.changesOf(selected.id)"
        :events="history.eventsOf(selected.id)"
        :now="history.now.value"
      />
    </template>
    <div v-else-if="live.ready" class="empty" role="img" :aria-label="t('common.notFound')"><Icon name="x" /></div>
  </main>
</template>
