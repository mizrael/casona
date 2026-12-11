<script setup lang="ts">
defineProps<{ on: boolean; label: string; disabled?: boolean }>()
defineEmits<{ toggle: [] }>()
</script>

<template>
  <button class="toggle" type="button" role="switch" :aria-checked="on" :aria-label="label" :disabled="disabled" @click="$emit('toggle')"></button>
</template>
