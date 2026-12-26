<script setup lang="ts">
import { t } from '../i18n'
import { HEALTH_LABEL, type Health } from '../integrations'

defineProps<{ health: Health }>()
</script>

<template>
  <span v-if="health !== 'ok'" :class="['health', health]">{{ t(HEALTH_LABEL[health]) }}</span>
</template>
