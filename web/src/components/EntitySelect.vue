<script setup lang="ts">
import { computed } from 'vue'
import type { Entity } from '../api/client'
import { layout } from '../layout'
import { live } from '../live'
import { roomOf } from '../rooms'
import Icon from './Icon.vue'

const props = defineProps<{ entities: Entity[]; label: string }>()
const model = defineModel<string>({ required: true })
const id = `sel-${Math.random().toString(36).slice(2, 8)}`
const options = computed(() =>
  props.entities.map((e) => {
    const d = live.devices.get(e.device)
    return { id: e.id, text: `${e.name} · ${roomOf(layout.rooms, d)?.name ?? d?.name ?? ''}` }
  }),
)
</script>

<template>
  <div class="field">
    <label :for="id"><Icon name="cpu" />{{ label }}</label>
    <select :id="id" v-model="model">
      <option v-for="o in options" :key="o.id" :value="o.id">{{ o.text }}</option>
    </select>
  </div>
</template>
