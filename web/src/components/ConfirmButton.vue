<script setup lang="ts">
import { onBeforeUnmount, ref } from 'vue'
import Icon from './Icon.vue'
import type { IconName } from '../icons'

withDefaults(defineProps<{ label: string; confirm: string; big?: boolean; icon?: IconName }>(), { icon: 'trash' })
const emit = defineEmits<{ confirm: [] }>()
const armed = ref(false)
let timer: ReturnType<typeof setTimeout> | undefined

function click() {
  if (armed.value) {
    armed.value = false
    clearTimeout(timer)
    emit('confirm')
    return
  }
  armed.value = true
  timer = setTimeout(() => (armed.value = false), 4000)
}

onBeforeUnmount(() => clearTimeout(timer))
</script>

<template>
  <button
    type="button"
    :class="big ? 'btn danger' : 'icon-btn'"
    :data-armed="armed ? '' : undefined"
    :aria-label="armed ? confirm : label"
    @click="click"
    @blur="armed = false"
  >
    <Icon :name="icon" />
    <template v-if="armed">{{ confirm }}</template>
    <template v-else-if="big">{{ label }}</template>
  </button>
</template>
