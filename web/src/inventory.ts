import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { api, type Device, type EntryInfo, type PluginInfo } from './api/client'
import { entryHealth, pluginHealth, type Health } from './integrations'
import { live } from './live'
import { REFRESH_MS } from './logs'
import { latest, throttled } from './throttle'

export function useInventory() {
  const plugins = ref<PluginInfo[]>([])
  const entries = ref<EntryInfo[]>([])
  const loaded = ref(false)

  const load = latest(
    () => Promise.all([api.GET('/plugins'), api.GET('/entries')]),
    ([p, e]) => {
      plugins.value = p.data ?? []
      entries.value = e.data ?? []
      loaded.value = true
    },
  )
  const refresh = throttled(load, REFRESH_MS)

  onMounted(load)
  watch(() => live.logsRevision, refresh.schedule)
  onBeforeUnmount(refresh.cancel)

  const online = (id: string) => plugins.value.some((p) => p.id === id && p.online)
  const devicesOf = (entry: string): Device[] => [...live.devices.values()].filter((d) => d.entry === entry)
  const health = (e: EntryInfo): Health => entryHealth(e, online(e.plugin), devicesOf(e.id))
  const pluginHealthOf = (p: PluginInfo): Health =>
    pluginHealth(
      p,
      entries.value.filter((e) => e.plugin === p.id).map(health),
    )
  const sortedEntries = computed(() =>
    [...entries.value].sort((a, b) => a.plugin.localeCompare(b.plugin) || a.title.localeCompare(b.title)),
  )

  return { plugins, entries: sortedEntries, loaded, load, online, devicesOf, health, pluginHealth: pluginHealthOf }
}
