<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Widget } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import DashboardChips from '../components/DashboardChips.vue'
import Icon from '../components/Icon.vue'
import WidgetView from '../components/WidgetView.vue'
import { commandError } from '../commands'
import { HOME, layout, loadLayout } from '../layout'
import { live } from '../live'
import { isAdmin, logout } from '../session'
import { MAX_WIDGETS, defaultHome } from '../widgets'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const id = computed(() => (route.params.id ? Number(route.params.id) : HOME))
const dashboard = computed(() => layout.dashboards.find((d) => d.id === id.value))
usePageTitle(() => dashboard.value?.name)
const editing = ref(false)
const error = ref('')
const widgets = computed<Widget[]>(() => {
  const list = dashboard.value?.widgets ?? []
  if (list.length || id.value !== HOME || editing.value) return list
  return defaultHome(layout.rooms, live.devices.values())
})

watch(
  () => route.query.edit,
  (v) => (editing.value = v === '1' && isAdmin()),
  { immediate: true },
)

function setEditing(on: boolean) {
  router.replace({ query: on ? { edit: '1' } : {} })
}

async function move(index: number, by: number) {
  const d = dashboard.value
  if (!d) return
  const to = index + by
  if (to < 0 || to >= d.widgets.length) return
  const list = d.widgets.slice()
  ;[list[index], list[to]] = [list[to], list[index]]
  const before = d.widgets
  d.widgets = list
  const { response, error: e } = await api.PUT('/dashboards/{id}/order', {
    params: { path: { id: d.id } },
    body: { ids: list.map((w) => w.id) },
  })
  error.value = response.ok ? '' : errorText(e)
  if (!response.ok) d.widgets = before
  void loadLayout()
}

async function remove(widget: Widget) {
  const d = dashboard.value
  if (!d) return
  const { response, error: e } = await api.DELETE('/widgets/{id}', { params: { path: { id: widget.id } } })
  error.value = response.ok ? '' : errorText(e)
  if (response.ok) d.widgets = d.widgets.filter((w) => w.id !== widget.id)
  void loadLayout()
}

async function removeDashboard() {
  const { response, error: e } = await api.DELETE('/dashboards/{id}', { params: { path: { id: id.value } } })
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  layout.dashboards = layout.dashboards.filter((d) => d.id !== id.value)
  void loadLayout()
  router.replace({ name: 'home' })
}

async function signOut() {
  await logout()
  router.replace({ name: 'login' })
}
</script>

<template>
  <main :class="['app', { editing }]">
    <header class="top">
      <h1>{{ dashboard?.name ?? '' }}</h1>
      <template v-if="isAdmin() && dashboard">
        <button v-if="editing" class="btn" type="button" @click="setEditing(false)"><Icon name="check" />Done</button>
        <button v-else class="icon-btn" type="button" aria-label="Edit dashboard" @click="setEditing(true)"><Icon name="edit" /></button>
      </template>
      <button v-else-if="!isAdmin()" class="icon-btn" type="button" aria-label="Sign out" @click="signOut"><Icon name="logout" /></button>
    </header>
    <DashboardChips :current="id" :adding="!editing" />
    <p class="error" role="alert">{{ error || commandError }}</p>
    <div v-if="!live.ready || !layout.loaded" class="empty" role="status" aria-label="Loading"><Icon name="wifi" /></div>
    <div v-else-if="!dashboard" class="empty" role="img" aria-label="Not found"><Icon name="x" /></div>
    <div v-else class="widgets">
      <WidgetView v-for="(w, i) in widgets" :key="w.id" :widget="w">
        <div v-if="editing" class="tools">
          <button class="icon-btn" type="button" aria-label="Move up" :disabled="i === 0" @click="move(i, -1)"><Icon name="up" /></button>
          <button class="icon-btn" type="button" aria-label="Move down" :disabled="i === widgets.length - 1" @click="move(i, 1)"><Icon name="down" /></button>
          <ConfirmButton class="remove" label="Remove widget" confirm="Remove" @confirm="remove(w)" />
        </div>
      </WidgetView>
      <RouterLink
        v-if="editing && widgets.length < MAX_WIDGETS"
        class="addtile"
        :to="{ name: 'widget-new', params: { id } }"
        aria-label="Add widget"
      >
        <Icon name="plus" size="xl" />
      </RouterLink>
      <div v-else-if="!editing && widgets.length === 0" class="empty" role="img" aria-label="Empty"><Icon name="layout" /></div>
    </div>
    <div v-if="editing && dashboard && id !== HOME" class="center room-delete">
      <ConfirmButton big label="Delete" :confirm="`Delete ${dashboard.name}`" @confirm="removeDashboard" />
    </div>
  </main>
</template>
