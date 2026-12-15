<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { Entity } from '../api/client'
import EntityMain from '../components/EntityMain.vue'
import Icon from '../components/Icon.vue'
import { commandError } from '../commands'
import { clock, useHistory } from '../history'
import { t } from '../i18n'
import { deviceEntities, formatState, tileIcon } from '../kinds'
import { layout } from '../layout'
import { live } from '../live'
import { roomIcon, roomOf } from '../rooms'
import { isAdmin } from '../session'
import { usePageTitle } from '../title'

const CONTROLS = ['thermostat', 'switch', 'camera', 'button', 'media_player']

const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.id))
const device = computed(() => live.devices.get(id.value))
usePageTitle(() => device.value?.name)
const room = computed(() => roomOf(layout.rooms, device.value))
const entities = computed(() => deviceEntities(id.value, live.entities.values()))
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

function back() {
  if (window.history.state?.back) router.back()
  else router.push('/')
}
</script>

<template>
  <main class="app" :class="{ narrow: selected?.kind !== 'media_player' }">
    <header class="top">
      <button class="icon-btn" type="button" :aria-label="t('common.back')" @click="back"><Icon name="back" /></button>
      <h1>
        {{ device?.name ?? '' }}
        <span v-if="room" class="pill"><Icon :name="roomIcon(room)" />{{ room.name }}</span>
      </h1>
      <RouterLink v-if="device && isAdmin()" class="icon-btn" :to="{ name: 'device-edit', params: { id } }" :aria-label="t('device.edit')">
        <Icon name="edit" />
      </RouterLink>
    </header>
    <p class="error" role="alert">{{ commandError }}</p>
    <template v-if="device && selected">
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
        :control="CONTROLS.includes(selected.kind)"
        :changes="history.changesOf(selected.id)"
        :events="history.eventsOf(selected.id)"
        :now="history.now.value"
      />
    </template>
    <div v-else-if="live.ready" class="empty" role="img" :aria-label="t('common.notFound')"><Icon name="x" /></div>
  </main>
</template>
