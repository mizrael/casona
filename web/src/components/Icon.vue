<script setup lang="ts">
import { computed } from 'vue'
import { ICONS, type IconName } from '../icons'

const props = defineProps<{ name: IconName; size?: 'lg' | 'xl' }>()
const elements = computed(() => ICONS[props.name])
</script>

<template>
  <svg :class="['i', size]" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
    <component :is="tag" v-for="([tag, attrs], i) in elements" :key="i" v-bind="attrs" />
  </svg>
</template>
