<script setup lang="ts">
import { computed, ref } from 'vue'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { t } from '../i18n'
import { layout, loadLayout } from '../layout'
import { live } from '../live'
import { roomIcon } from '../rooms'

const error = ref('')
const counts = computed(() => {
  const out = new Map<number, number>()
  for (const d of live.devices.values()) if (d.room != null) out.set(d.room, (out.get(d.room) ?? 0) + 1)
  return out
})

async function move(index: number, by: number) {
  const ids = layout.rooms.map((r) => r.id)
  const to = index + by
  if (to < 0 || to >= ids.length) return
  ;[ids[index], ids[to]] = [ids[to], ids[index]]
  const before = layout.rooms
  layout.rooms = ids.map((id) => before.find((r) => r.id === id)!)
  const { response, error: e } = await api.PUT('/rooms/order', { body: { ids } })
  error.value = response.ok ? '' : errorText(e)
  if (!response.ok) layout.rooms = before
  void loadLayout()
}
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <p class="error" role="alert">{{ error }}</p>
    <section v-if="layout.rooms.length" class="card">
      <div v-for="(r, i) in layout.rooms" :key="r.id" class="row roomrow">
        <RouterLink :to="{ name: 'room-edit', params: { id: r.id } }">
          <span class="ico"><Icon :name="roomIcon(r)" /></span>
          <span class="name">{{ r.name }}</span>
          <span class="pill" :aria-label="t((counts.get(r.id) ?? 0) === 1 ? 'rooms.devices.one' : 'rooms.devices.other', { n: counts.get(r.id) ?? 0 })"><Icon name="devices" />{{ counts.get(r.id) ?? 0 }}</span>
        </RouterLink>
        <button class="icon-btn" type="button" :aria-label="t('rooms.moveUp', { name: r.name })" :disabled="i === 0" @click="move(i, -1)"><Icon name="up" /></button>
        <button class="icon-btn" type="button" :aria-label="t('rooms.moveDown', { name: r.name })" :disabled="i === layout.rooms.length - 1" @click="move(i, 1)"><Icon name="down" /></button>
      </div>
    </section>
    <div v-else-if="layout.loaded" class="empty" role="img" :aria-label="t('rooms.empty')"><Icon name="house" /></div>
    <RouterLink class="btn fab" :to="{ name: 'room-new' }" :aria-label="t('title.newRoom')"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
