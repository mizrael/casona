<script setup lang="ts">
import { t } from '../i18n'
import Icon from './Icon.vue'

const props = defineProps<{ modelValue: number; step?: number; unit?: string; label: string; color?: string }>()
const emit = defineEmits<{ 'update:modelValue': [number] }>()

function change(sign: number) {
  const next = Math.round((props.modelValue + sign * (props.step ?? 0.5)) * 10) / 10
  emit('update:modelValue', next)
}
</script>

<template>
  <div class="stepper" role="group" :aria-label="label">
    <button type="button" :aria-label="t('stepper.lower', { label })" @click="change(-1)"><Icon name="minus" size="lg" /></button>
    <output aria-live="polite" :style="color ? { color } : undefined">{{ Number.isInteger(modelValue) ? modelValue : modelValue.toFixed(1) }}{{ unit ?? '' }}</output>
    <button type="button" :aria-label="t('stepper.higher', { label })" @click="change(1)"><Icon name="plus" size="lg" /></button>
  </div>
</template>
