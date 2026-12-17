<script setup lang="ts" generic="T extends string | boolean | number | null">
import type { IconName } from '../icons'
import Icon from './Icon.vue'

defineProps<{ options: { value: T; label: string; icon?: IconName }[]; label: string; small?: boolean }>()
const model = defineModel<T>({ required: true })
</script>

<template>
  <div :class="['seg', { small }]" role="group" :aria-label="label">
    <button v-for="o in options" :key="String(o.value)" type="button" :aria-pressed="model === o.value" @click="model = o.value">
      <Icon v-if="o.icon" :name="o.icon" />{{ o.label }}
    </button>
  </div>
</template>
