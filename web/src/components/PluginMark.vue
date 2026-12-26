<script setup lang="ts">
import { ref, watch } from 'vue'
import { pluginTitle } from '../integrations'

const props = defineProps<{ id: string; logo?: boolean }>()
const failed = ref(false)
watch(() => [props.id, props.logo], () => (failed.value = false))
</script>

<template>
  <img v-if="logo && !failed" class="mono logo" :src="`/api/v1/plugins/${encodeURIComponent(id)}/logo`" alt="" @error="failed = true" />
  <span v-else :class="['mono', id]" aria-hidden="true">{{ pluginTitle(id).charAt(0) }}</span>
</template>
