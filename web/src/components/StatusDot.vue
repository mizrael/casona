<script setup lang="ts">
import { t } from '../i18n'
import { HEALTH_LABEL, type Health } from '../integrations'
import Icon from './Icon.vue'

defineProps<{ health: Health }>()
</script>

<template>
  <span v-if="health === 'off'" class="offmark" role="img" :aria-label="t(HEALTH_LABEL[health])"><Icon name="power" /></span>
  <span v-else :class="['sdot', health === 'ok' ? '' : health]" role="img" :aria-label="t(HEALTH_LABEL[health])"></span>
</template>
