<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Room, type Widget, type WidgetType } from '../api/client'
import Choice from '../components/Choice.vue'
import Icon from '../components/Icon.vue'
import Seg from '../components/Seg.vue'
import WidgetView from '../components/WidgetView.vue'
import { WIDGET_KINDS, formatState, tileIcon } from '../kinds'
import { t } from '../i18n'
import { homeId, layout, loadLayout } from '../layout'
import { live } from '../live'
import { pluginTitle } from '../integrations'
import { metricValue, reading, useMetrics, type Metric } from '../metrics'
import { roomIcon, roomOf } from '../rooms'
import { WIDGET_TYPES, candidates } from '../widgets'
import type { IconName } from '../icons'

const PER_SCREEN = 5
const STEP_ICONS: IconName[] = ['layout', 'list', 'edit']

interface Item {
  key: string
  icon: IconName
  name: string
  small: string
  val: string
  room: Room | null
}

const route = useRoute()
const router = useRouter()
const dashboard = computed(() => Number(route.params.id))
const step = ref(1)
const type = ref<WidgetType | null>(null)
const picked = ref<string[]>([])
const system = ref(false)
const { snapshot, error: metricsError } = useMetrics(() => type.value === 'value' && system.value && step.value >= 2)
const metrics = computed(() => {
  const services = ['core', ...(snapshot.value?.services.map((s) => s.plugin) ?? [])]
  const keys: Metric['key'][] = ['cpu_cores', 'memory_bytes']
  return services.flatMap((plugin) => keys.map((key) => ({ plugin, key })))
})
const query = ref('')
const page = ref(0)
const title = ref('')
const error = ref('')
const busy = ref(false)
const max = computed(() => (type.value && type.value !== 'group' ? WIDGET_KINDS[type.value].max : 1))

const items = computed<Item[]>(() => {
  if (!type.value) return []
  const rank = (room: Room | null) => (room ? layout.rooms.indexOf(room) : layout.rooms.length)
  let list: Item[]
  if (system.value) {
    list = metrics.value.map((m) => {
      const v = metricValue(reading(snapshot.value, m.plugin)?.sample, m.key)
      return { key: `${m.plugin}:${m.key}`, icon: 'cpu', name: pluginTitle(m.plugin), small: v.label, val: `${v.value} ${v.unit}`, room: null }
    })
  } else if (type.value === 'group') {
    const rooms: Item[] = layout.rooms.map((r) => ({ key: `room:${r.id}`, icon: roomIcon(r), name: r.name, small: '', val: '', room: null }))
    const devices: Item[] = [...live.devices.values()].map((d) => ({
      key: `device:${d.id}`,
      icon: 'cpu' as IconName,
      name: d.name,
      small: '',
      val: '',
      room: roomOf(layout.rooms, d) ?? null,
    }))
    list = [...rooms, ...devices]
  } else {
    list = candidates(type.value, live.entities.values()).map((e) => {
      const device = live.devices.get(e.device)
      return { key: e.id, icon: tileIcon(e), name: e.name, small: device?.name ?? '', val: formatState(e), room: roomOf(layout.rooms, device) ?? null }
    })
  }
  const q = query.value.trim().toLowerCase()
  if (q) list = list.filter((i) => `${i.name} ${i.small} ${i.room?.name ?? ''}`.toLowerCase().includes(q))
  return list.sort((a, b) => rank(a.room) - rank(b.room) || a.name.localeCompare(b.name) || a.small.localeCompare(b.small))
})
const pages = computed(() => Math.max(1, Math.ceil(items.value.length / PER_SCREEN)))
const groups = computed(() => {
  const out: { room: Room | null; items: Item[] }[] = []
  for (const item of items.value.slice(page.value * PER_SCREEN, (page.value + 1) * PER_SCREEN)) {
    const last = out[out.length - 1]
    if (last && last.room === item.room) last.items.push(item)
    else out.push({ room: item.room, items: [item] })
  }
  return out
})

watch(query, () => (page.value = 0))
watch(system, () => {
  picked.value = []
  page.value = 0
  query.value = ''
})

const draft = computed<Widget | null>(() => {
  if (!type.value || picked.value.length === 0) return null
  const base = { id: -1, type: type.value, title: title.value.trim() || null }
  if (system.value) {
    const metric = metrics.value.find((m) => `${m.plugin}:${m.key}` === picked.value[0])
    return metric ? { ...base, metric } : null
  }
  if (type.value !== 'group') return { ...base, entities: picked.value }
  const [kind, value] = picked.value[0].split(/:(.*)/s)
  return kind === 'room' ? { ...base, room: Number(value) } : { ...base, device: value }
})

function choose(kind: WidgetType) {
  if (type.value !== kind) picked.value = []
  if (kind !== 'value') system.value = false
  type.value = kind
}

function toggle(key: string) {
  const i = picked.value.indexOf(key)
  if (i >= 0) picked.value.splice(i, 1)
  else if (max.value === 1) picked.value = [key]
  else if (picked.value.length < max.value) picked.value.push(key)
}

function close() {
  router.replace(dashboard.value === homeId() ? { name: 'home', query: { edit: '1' } } : { name: 'dashboard', params: { id: dashboard.value }, query: { edit: '1' } })
}

async function save() {
  if (!draft.value) return
  busy.value = true
  const d = draft.value
  const body = { type: d.type, title: d.title, entities: d.entities ?? [], device: d.device ?? null, room: d.room ?? null, metric: d.metric }
  const { data, error: e } = await api.POST('/dashboards/{id}/widgets', { params: { path: { id: dashboard.value } }, body })
  busy.value = false
  if (!data) {
    error.value = errorText(e)
    return
  }
  await loadLayout()
  close()
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <button class="icon-btn" type="button" :aria-label="t('common.close')" @click="close"><Icon name="x" /></button>
      <h1><Icon name="plus" /><span class="sr">{{ t('title.addWidget') }}</span></h1>
    </header>
    <nav class="steps" :aria-label="t('common.steps')">
      <template v-for="(icon, i) in STEP_ICONS" :key="i">
        <span v-if="i + 1 === step" class="now" aria-current="step"><Icon :name="icon" />{{ i + 1 }}</span>
        <button v-else-if="i + 1 < step" type="button" class="done" @click="step = i + 1"><Icon name="check" />{{ i + 1 }}</button>
        <span v-else><Icon :name="icon" />{{ i + 1 }}</span>
      </template>
    </nav>

    <template v-if="step === 1">
      <div role="group" :aria-label="t('widgets.type')">
        <Choice v-for="w in WIDGET_TYPES" :key="w.type" :icon="w.icon" :label="t(w.label)" :pressed="type === w.type" @pick="choose(w.type)" />
      </div>
      <div class="actions"><button class="btn block" type="button" :disabled="!type" @click="step = 2">{{ t('common.next') }}<Icon name="next" /></button></div>
    </template>

    <template v-else-if="step === 2">
      <Seg
        v-if="type === 'value'" v-model="system" small :label="t('widgets.value')" :options="[
          { value: false, label: t('nav.devices'), icon: 'devices' },
          { value: true, label: t('title.system'), icon: 'cpu' },
        ]"
      />
      <p v-if="metricsError" class="error" role="alert">{{ metricsError }}</p>
      <div class="search">
        <Icon name="search" />
        <input v-model="query" class="field-input" :aria-label="t('common.search')" autocomplete="off" />
      </div>
      <template v-for="g in groups" :key="g.room?.id ?? 'none'">
        <h3>
          <Icon :name="g.room ? roomIcon(g.room) : type === 'group' ? 'house' : 'dots'" />{{ g.room?.name ?? '' }}
          <span v-if="max > 1" class="pill hot count">{{ picked.length }} / {{ max }}</span>
        </h3>
        <div class="multi" role="group" :aria-label="g.room?.name ?? t('common.other')">
          <button v-for="item in g.items" :key="item.key" type="button" :aria-pressed="picked.includes(item.key)" @click="toggle(item.key)">
            <span class="ico"><Icon :name="item.icon" /></span>
            <span class="name">{{ item.name }}<small v-if="item.small">{{ item.small }}</small></span>
            <span v-if="item.val" class="val">{{ item.val }}</span>
            <span class="box"><Icon name="check" /></span>
          </button>
        </div>
      </template>
      <div v-if="items.length === 0" class="empty" role="img" :aria-label="t('common.nothing')"><Icon name="search" /></div>
      <div v-if="pages > 1" class="pager">
        <button class="icon-btn" type="button" :aria-label="t('common.previous')" :disabled="page === 0" @click="page--"><Icon name="up" /></button>
        <span>{{ page + 1 }} / {{ pages }}</span>
        <button class="icon-btn" type="button" :aria-label="t('common.more')" :disabled="page >= pages - 1" @click="page++"><Icon name="down" /></button>
      </div>
      <div class="actions">
        <button class="btn secondary" type="button" :aria-label="t('common.back')" @click="step = 1"><Icon name="back" /></button>
        <button class="btn block" type="button" :disabled="!draft" @click="step = 3">{{ t('common.next') }}<Icon name="next" /></button>
      </div>
    </template>

    <template v-else>
      <div class="field">
        <label for="title"><Icon name="edit" />{{ t('common.title') }}</label>
        <input id="title" v-model="title" maxlength="40" autocomplete="off" />
      </div>
      <WidgetView v-if="draft" :widget="draft" :metrics="snapshot" preview />
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button class="btn secondary" type="button" :aria-label="t('common.back')" @click="step = 2"><Icon name="back" /></button>
        <button class="btn block" type="button" :disabled="busy || !draft" @click="save"><Icon name="check" />{{ t('common.done') }}</button>
      </div>
    </template>
  </main>
</template>
