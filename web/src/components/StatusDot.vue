<script setup lang="ts">
import { t } from '../i18n'
import { HEALTH_LABEL, type Health } from '../integrations'

defineProps<{ health: Health }>()
</script>

<template>
  <span :class="['sdot', health === 'ok' ? '' : health]" role="img" :aria-label="t(HEALTH_LABEL[health])"></span>
</template>
