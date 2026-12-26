<script setup lang="ts">
import { t } from '../i18n'
import { pluginTitle, type Health } from '../integrations'
import HealthText from './HealthText.vue'
import Icon from './Icon.vue'
import PluginMark from './PluginMark.vue'

defineProps<{ id: string; tab: 'devices' | 'connections' | 'log' | 'about'; health?: Health; canAdd?: boolean; logo?: boolean }>()
</script>

<template>
  <header class="top integration-head">
    <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
    <h1><PluginMark :id="id" :logo="logo" />{{ pluginTitle(id) }}</h1>
    <HealthText v-if="health" :health="health" />
    <slot />
    <RouterLink v-if="canAdd" class="btn" :to="{ name: 'plugin-setup', params: { id } }"><Icon name="plus" />{{ t('integrations.addConnection') }}</RouterLink>
  </header>
  <nav class="seg small settings-tabs integration-tabs" :aria-label="pluginTitle(id)">
    <RouterLink :to="{ name: 'integration', params: { id } }" replace :aria-current="tab === 'devices' ? 'page' : undefined">{{ t('nav.devices') }}</RouterLink>
    <RouterLink :to="{ name: 'integration', params: { id }, query: { tab: 'connections' } }" replace :aria-current="tab === 'connections' ? 'page' : undefined">{{ t('integrations.connections') }}</RouterLink>
    <RouterLink :to="{ name: 'integration', params: { id }, query: { tab: 'log' } }" replace :aria-current="tab === 'log' ? 'page' : undefined">{{ t('logs.log') }}</RouterLink>
    <RouterLink :to="{ name: 'integration-info', params: { id } }" replace :aria-current="tab === 'about' ? 'page' : undefined">{{ t('info.info') }}</RouterLink>
  </nav>
</template>
