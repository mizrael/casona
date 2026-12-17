<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { addressUrl, SUFFIX } from '../address'
import { api } from '../api/client'
import DeviceTree from '../components/DeviceTree.vue'
import Icon from '../components/Icon.vue'
import { deviceRows, deviceTree } from '../deviceTree'
import { t } from '../i18n'
import { layout } from '../layout'
import { live } from '../live'

const route = useRoute()
const router = useRouter()
const rows = computed(() => deviceRows([...live.devices.values()], live.entities.values(), layout.rooms))
const types = computed(() => [...new Set(rows.value.map((r) => r.type))]
  .map((value) => ({ value, label: t(value) }))
  .sort((a, b) => a.label.localeCompare(b.label)))
const rooms = computed(() => [
  ...layout.rooms.map((r) => ({ value: String(r.id), label: r.name })),
  { value: 'none', label: t('rooms.none') },
])
const type = computed(() => types.value.find((o) => o.value === route.query.type))
const room = computed(() => rooms.value.find((o) => o.value === route.query.room))
const filters = computed(() => [
  { key: 'type', icon: 'devices', all: t('devices.types'), options: types.value, selected: type.value },
  { key: 'room', icon: 'house', all: t('devices.rooms'), options: rooms.value, selected: room.value },
] as const)
const tree = computed(() => deviceTree(rows.value, type.value?.value, room.value?.value))

const secure = ref<{ host: string; url: string } | null>(null)
watch(
  () => live.lost,
  async (lost) => {
    if (!lost || secure.value) return
    const data = await api.GET('/address').then((r) => r.data, () => undefined)
    if (data?.name && `${data.name}${SUFFIX}` !== location.hostname) {
      secure.value = { host: `${data.name}${SUFFIX}`, url: addressUrl(data.name, location.port) }
    }
  },
  { immediate: true },
)

function change(key: string, event: Event) {
  if (event.target instanceof HTMLSelectElement) {
    router.replace({ query: { ...route.query, [key]: event.target.value || undefined } })
  }
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <h1>{{ t('nav.devices') }}<span v-if="type || room" class="pill" aria-live="polite">{{ tree.count }}</span></h1>
      <button v-if="type || room" class="icon-btn" :aria-label="t('devices.reset')" @click="router.replace({ query: {} })"><Icon name="x" /></button>
    </header>
    <div class="device-filters">
      <label v-for="f in filters" :key="f.key" :class="{ active: f.selected }">
        <Icon :name="f.icon" /><span>{{ f.selected?.label ?? f.all }}</span><Icon name="down" />
        <select :aria-label="f.all" :value="f.selected?.value ?? ''" @change="change(f.key, $event)">
          <option value="">{{ f.all }}</option>
          <option v-for="o in f.options" :key="o.value" :value="o.value">{{ o.label }}</option>
        </select>
      </label>
    </div>
    <div v-if="live.lost" :class="['empty', 'state', { small: tree.count }]" role="alert">
      <Icon name="wifioff" />
      <strong>{{ t('devices.offline') }}</strong>
      <a v-if="secure" class="btn" :href="secure.url"><Icon name="ext" />{{ t('common.open') }} {{ secure.host }}</a>
    </div>
    <section v-if="tree.count" class="card device-list"><DeviceTree :branches="tree.branches" details /></section>
    <div v-else-if="live.ready" class="empty small" role="img" :aria-label="t('devices.empty')"><Icon name="search" /></div>
    <div v-else-if="!live.lost" class="empty state" role="status"><Icon name="auto" class="spin" /><strong>{{ t('devices.connecting') }}</strong></div>
  </main>
</template>
