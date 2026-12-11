<script setup lang="ts">
import { HEALTH_LABEL, type Health } from '../integrations'

defineProps<{ health: Health }>()
</script>

<template>
  <span :class="['sdot', health === 'ok' ? '' : health]" role="img" :aria-label="HEALTH_LABEL[health]"></span>
</template>
