<script setup lang="ts">
import type { IconName } from '../icons'
import Icon from './Icon.vue'

defineProps<{ icon: IconName; label: string; pressed: boolean; disabled?: boolean }>()
defineEmits<{ pick: [] }>()
</script>

<template>
  <button class="choice" type="button" :aria-pressed="pressed" :disabled="disabled" @click="$emit('pick')">
    <span :class="['ico', { on: pressed }]"><Icon :name="icon" /></span><span>{{ label }}</span>
  </button>
</template>
