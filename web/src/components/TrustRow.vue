<script setup lang="ts">
import type { IconName } from '../icons'
import Icon from './Icon.vue'
import Toggle from './Toggle.vue'

defineProps<{ icon: IconName; label: string; value: string; on: boolean; disabled?: boolean }>()
defineEmits<{ toggle: [] }>()
</script>

<template>
  <div class="card row trust">
    <span class="ico"><Icon :name="icon" /></span>
    <span class="name">{{ `${label} ` }}<b>{{ value }}</b></span>
    <Toggle :on="on" :label="`${label} ${value}`" :disabled="disabled" @toggle="$emit('toggle')" />
  </div>
</template>
