<script setup lang="ts">
import type { Room } from '../api/client'
import { t } from '../i18n'
import { roomIcon } from '../rooms'
import Icon from './Icon.vue'

defineProps<{ rooms: Room[]; modelValue: number | null; label?: string; showNone?: boolean }>()
const emit = defineEmits<{ 'update:modelValue': [number | null]; new: [] }>()
</script>

<template>
  <div class="chipset" role="group" :aria-label="label ?? t('common.room')">
    <button v-if="showNone" type="button" :aria-pressed="modelValue === null" @click="emit('update:modelValue', null)">
      {{ t('rooms.none') }}
    </button>
    <button
      v-for="r in rooms"
      :key="r.id"
      type="button"
      :aria-pressed="modelValue === r.id"
      @click="emit('update:modelValue', !showNone && modelValue === r.id ? null : r.id)"
    >
      <Icon :name="roomIcon(r)" />{{ r.name }}
    </button>
    <button class="new" type="button" :aria-label="t('title.newRoom')" @click="emit('new')"><Icon name="plus" /></button>
  </div>
</template>
