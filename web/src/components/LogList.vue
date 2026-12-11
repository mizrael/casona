<script setup lang="ts">
import type { LogEntry } from '../api/client'
import { LEVEL_ICON, logTime, pluginTitle } from '../integrations'
import Icon from './Icon.vue'

defineProps<{ logs: LogEntry[]; filter?: boolean }>()

const LEVEL_LABEL = { info: 'Info', warning: 'Warning', error: 'Error' } as const
</script>

<template>
  <ul class="events log">
    <li v-for="l in logs" :key="l.id">
      <span :class="['lvl', l.level]" role="img" :aria-label="LEVEL_LABEL[l.level]"><Icon :name="LEVEL_ICON[l.level]" /></span>
      <span class="msg">
        <small>
          <RouterLink v-if="filter" :to="{ name: 'logs', query: { plugin: l.plugin } }">
            <span :class="['mono', 'xs', l.plugin]" aria-hidden="true">{{ l.plugin.charAt(0).toUpperCase() }}</span>{{ pluginTitle(l.plugin) }}
          </RouterLink>
          <template v-else>
            <span :class="['mono', 'xs', l.plugin]" aria-hidden="true">{{ l.plugin.charAt(0).toUpperCase() }}</span>{{ pluginTitle(l.plugin) }}
          </template>
          <span v-if="l.source === 'plugin'" role="img" aria-label="From the integration"><Icon name="plug" /></span>
        </small>
        {{ l.message }}
      </span>
      <time :datetime="new Date(l.time).toISOString()">{{ logTime(l.time) }}</time>
    </li>
  </ul>
</template>
