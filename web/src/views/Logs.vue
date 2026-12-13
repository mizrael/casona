<script setup lang="ts">
import { computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import type { LogLevel } from '../api/client'
import Icon from '../components/Icon.vue'
import LogList from '../components/LogList.vue'
import Seg from '../components/Seg.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { t, type Key } from '../i18n'
import { pluginTitle } from '../integrations'
import { useLogs } from '../logs'

type Level = LogLevel | 'all'

const LEVELS: { value: Level; label: Key; icon: 'list' | 'warn' | 'err' }[] = [
  { value: 'all', label: 'logs.allLevels', icon: 'list' },
  { value: 'warning', label: 'logs.warnings', icon: 'warn' },
  { value: 'error', label: 'logs.errors', icon: 'err' },
]
const levels = computed(() => LEVELS.map((l) => ({ ...l, label: t(l.label) })))

const route = useRoute()
const router = useRouter()
const plugin = computed(() => (typeof route.query.plugin === 'string' ? route.query.plugin : undefined))
const level = computed<Level>({
  get: () => {
    const q = route.query.level
    if (q === 'warning' || q === 'error' || q === 'all') return q
    return plugin.value ? 'all' : 'warning'
  },
  set: (value) => router.replace({ query: { ...route.query, level: value } }),
})
const { logs, loaded } = useLogs(() => ({
  plugin: plugin.value,
  level: level.value === 'all' ? undefined : level.value,
}))
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <div class="filters">
      <span v-if="plugin" class="chip-x">
        <span :class="['mono', 'xs', plugin]" aria-hidden="true">{{ plugin.charAt(0).toUpperCase() }}</span>{{ pluginTitle(plugin) }}
        <RouterLink :to="{ name: 'logs', query: { ...route.query, plugin: undefined } }" :aria-label="t('logs.clearFilter')"><Icon name="x" /></RouterLink>
      </span>
      <Seg v-model="level" :options="levels" :label="t('logs.level')" small />
    </div>
    <section v-if="logs.length" class="card"><LogList :logs="logs" /></section>
    <div v-else-if="loaded" class="empty small" role="img" :aria-label="t('common.empty')"><Icon name="log" /></div>
  </main>
</template>
