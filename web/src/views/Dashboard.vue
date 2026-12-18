<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Widget } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import DashboardChips from '../components/DashboardChips.vue'
import Icon from '../components/Icon.vue'
import Voice from '../components/Voice.vue'
import WidgetView from '../components/WidgetView.vue'
import { commandError } from '../commands'
import { t } from '../i18n'
import { homeId, layout, loadLayout } from '../layout'
import { live } from '../live'
import { useMetrics } from '../metrics'
import { isAdmin, logout } from '../session'
import { MAX_WIDGETS, defaultHome, moved, resolve, widgetTitle } from '../widgets'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const atHome = computed(() => !route.params.id)
const id = computed(() => (atHome.value ? homeId() : Number(route.params.id)))
const dashboard = computed(() => layout.dashboards.find((d) => d.id === id.value))
usePageTitle(() => dashboard.value?.name ?? t('title.home'))
const editing = computed(() => route.query.edit === '1' && isAdmin() && !!dashboard.value)
const error = ref('')
const widgets = computed<Widget[]>(() => {
  const list = dashboard.value?.widgets ?? []
  if (list.length || !atHome.value || editing.value) return list
  return defaultHome(layout.rooms, live.devices.values())
})

const { snapshot, error: metricsError } = useMetrics(() => widgets.value.some((w) => w.metric))

watch(id, (now, before) => {
  if (editing.value && before != null && now !== before) setEditing(false)
})

watch(
  () => [layout.loaded, atHome.value, dashboard.value?.id, dashboard.value?.home],
  () => {
    if (layout.loaded && !atHome.value && (!dashboard.value || dashboard.value.home)) {
      router.replace({ name: 'home', query: dashboard.value ? route.query : {} })
    }
  },
  { immediate: true },
)

function setEditing(on: boolean) {
  router.replace({ query: on ? { edit: '1' } : {} })
}

async function save(before: Widget[]) {
  const d = dashboard.value
  if (!d || d.widgets.every((w, i) => w.id === before[i]?.id)) return
  const { response, error: e } = await api.PUT('/dashboards/{id}/order', {
    params: { path: { id: d.id } },
    body: { ids: d.widgets.map((w) => w.id) },
  })
  error.value = response.ok ? '' : errorText(e)
  if (!response.ok) d.widgets = before
  void loadLayout()
}

async function move(index: number, by: number) {
  const d = dashboard.value
  const to = index + by
  if (!d || to < 0 || to >= d.widgets.length) return
  const before = d.widgets
  d.widgets = moved(before, index, to)
  await save(before)
}

const DRAG_DISTANCE = 8
const HOLD_MS = 300
const dragging = ref<number | null>(null)
let grabbed: { index: number; x: number; y: number; before: Widget[]; touch: boolean } | null = null
let hold: ReturnType<typeof setTimeout> | undefined

function block(e: TouchEvent) {
  if (dragging.value !== null) e.preventDefault()
}

function release() {
  clearTimeout(hold)
  window.removeEventListener('touchmove', block)
  grabbed = null
  dragging.value = null
}

function grab(e: PointerEvent, index: number) {
  const d = dashboard.value
  if (!editing.value || !d || e.button !== 0 || (e.target as HTMLElement).closest('button, a')) return
  const touch = e.pointerType !== 'mouse'
  grabbed = { index, x: e.clientX, y: e.clientY, before: d.widgets, touch }
  ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
  window.addEventListener('touchmove', block, { passive: false })
  if (touch) hold = setTimeout(() => grabbed && (dragging.value = grabbed.index), HOLD_MS)
}

function drag(e: PointerEvent) {
  const d = dashboard.value
  if (!grabbed || !d) return
  if (dragging.value === null) {
    if (Math.hypot(e.clientX - grabbed.x, e.clientY - grabbed.y) < DRAG_DISTANCE) return
    if (grabbed.touch) return release()
    dragging.value = grabbed.index
  }
  const over = (document.elementFromPoint(e.clientX, e.clientY) as HTMLElement | null)?.closest<HTMLElement>('[data-index]')
  const to = over ? Number(over.dataset.index) : -1
  if (to < 0 || to === dragging.value) return
  d.widgets = moved(d.widgets, dragging.value, to)
  dragging.value = to
}

async function drop() {
  const before = dragging.value === null ? null : grabbed?.before
  release()
  if (before) await save(before)
}

onBeforeUnmount(release)

function widgetName(w: Widget): string {
  return widgetTitle(w, resolve(w, { devices: live.devices, entities: live.entities, rooms: layout.rooms }))
}

async function remove(widget: Widget) {
  const d = dashboard.value
  if (!d) return
  const { response, error: e } = await api.DELETE('/widgets/{id}', { params: { path: { id: widget.id } } })
  error.value = response.ok ? '' : errorText(e)
  if (response.ok) d.widgets = d.widgets.filter((w) => w.id !== widget.id)
  void loadLayout()
}

async function signOut() {
  await logout()
  router.replace({ name: 'login' })
}
</script>

<template>
  <main :class="['app', { editing }]">
    <header class="top">
      <h1>{{ dashboard?.name ?? t('title.home') }}</h1>
      <template v-if="isAdmin() && dashboard">
        <button v-if="editing" class="btn" type="button" @click="setEditing(false)"><Icon name="check" />{{ t('common.done') }}</button>
        <button v-else class="icon-btn" type="button" :aria-label="t('dashboard.edit')" @click="setEditing(true)"><Icon name="edit" /></button>
      </template>
      <template v-else-if="!isAdmin()">
        <RouterLink class="icon-btn" :to="{ name: 'profile' }" :aria-label="t('title.profile')"><Icon name="user" /></RouterLink>
        <button class="icon-btn" type="button" :aria-label="t('common.signOut')" @click="signOut"><Icon name="logout" /></button>
      </template>
    </header>
    <DashboardChips v-if="!editing" :current="atHome ? null : id" />
    <p class="error" role="alert">{{ error || commandError || metricsError }}</p>
    <div v-if="!live.ready || !layout.loaded" class="empty" role="status" :aria-label="t('common.loading')"><Icon name="wifi" /></div>
    <div v-else-if="!dashboard && !atHome" class="empty" role="img" :aria-label="t('common.notFound')"><Icon name="x" /></div>
    <div v-else class="widgets">
      <WidgetView
        v-for="(w, i) in widgets"
        :key="w.id"
        :class="{ dragging: dragging === i }"
        :widget="w"
        :metrics="w.metric ? snapshot : undefined"
        :data-index="editing ? i : undefined"
        @pointerdown="grab($event, i)"
        @pointermove="drag"
        @pointerup="drop"
        @pointercancel="release"
      >
        <div v-if="editing" class="tools">
          <button class="icon-btn" type="button" :aria-label="t('dashboard.moveUp')" :disabled="i === 0" @click="move(i, -1)"><Icon name="up" /></button>
          <button class="icon-btn" type="button" :aria-label="t('dashboard.moveDown')" :disabled="i === widgets.length - 1" @click="move(i, 1)"><Icon name="down" /></button>
          <ConfirmButton class="remove" :label="t('dashboard.removeWidget')" :title="widgetName(w) ? t('confirm.remove', { name: widgetName(w) }) : t('confirm.removeWidget')" :confirm="t('common.remove')" @confirm="remove(w)">
            <p>{{ t('confirm.widget') }}</p>
          </ConfirmButton>
        </div>
      </WidgetView>
      <RouterLink
        v-if="editing && widgets.length < MAX_WIDGETS"
        class="addtile"
        :to="{ name: 'widget-new', params: { id: dashboard?.id ?? '' } }"
        :aria-label="t('title.addWidget')"
      >
        <Icon name="plus" size="xl" />
      </RouterLink>
      <div v-else-if="!editing && widgets.length === 0" class="empty" role="img" :aria-label="t('common.empty')"><Icon name="layout" /></div>
    </div>
    <Voice v-if="!editing" />
  </main>
</template>

<style scoped>
.app:not(.editing) { padding-bottom: 184px; }
.app.solo { padding-bottom: 120px; }
@media (min-width: 900px) { .app:not(.editing) { padding-bottom: 128px; } }
</style>
