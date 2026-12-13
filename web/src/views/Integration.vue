<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import Icon from '../components/Icon.vue'
import LogList from '../components/LogList.vue'
import StatusDot from '../components/StatusDot.vue'
import { t } from '../i18n'
import { groupIcon, pluginTitle } from '../integrations'
import { useInventory } from '../inventory'
import { live } from '../live'
import { useLogs } from '../logs'
import { usePageTitle } from '../title'

const route = useRoute()
const id = computed(() => String(route.params.id))
usePageTitle(() => pluginTitle(id.value))
const { plugins, entries, devicesOf, health, pluginHealth } = useInventory()
const plugin = computed(() => plugins.value.find((p) => p.id === id.value))
const accounts = computed(() => entries.value.filter((e) => e.plugin === id.value))
const { logs } = useLogs(() => ({ plugin: id.value, limit: 5 }))

function icon(entry: string) {
  const devices = new Set(devicesOf(entry).map((d) => d.id))
  return groupIcon([...live.entities.values()].filter((e) => devices.has(e.device)))
}
</script>

<template>
  <main class="app">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1>
        <span :class="['mono', id]" aria-hidden="true">{{ id.charAt(0).toUpperCase() }}</span>{{ pluginTitle(id) }}
        <StatusDot v-if="plugin" :health="pluginHealth(plugin)" />
      </h1>
    </header>
    <div class="device">
      <div>
        <section v-if="accounts.length" class="card">
          <RouterLink v-for="e in accounts" :key="e.id" class="row" :to="{ name: 'device-group', params: { entry: e.id } }">
            <span class="ico"><Icon name="user" /></span>
            <span class="name">{{ e.title }}</span>
            <span class="pill"><Icon :name="icon(e.id)" />{{ devicesOf(e.id).length }}</span>
            <StatusDot :health="health(e)" />
            <span class="chev"><Icon name="next" /></span>
          </RouterLink>
        </section>
        <div class="actions">
          <RouterLink v-if="plugin?.online" class="btn block" :to="{ name: 'plugin-setup', params: { id } }"><Icon name="plus" />{{ t('common.add') }}</RouterLink>
        </div>
      </div>
      <section class="card" :aria-label="t('logs.log')">
        <h3 class="log-head">
          <Icon name="log" />{{ t('logs.log') }}
          <RouterLink class="icon-btn" :to="{ name: 'logs', query: { plugin: id } }" :aria-label="t('logs.all', { name: pluginTitle(id) })"><Icon name="ext" /></RouterLink>
        </h3>
        <LogList :logs="logs" />
      </section>
    </div>
  </main>
</template>
