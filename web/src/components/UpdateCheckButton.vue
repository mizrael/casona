<script setup lang="ts">
import { t } from '../i18n'
import Icon from './Icon.vue'

defineProps<{ checking: boolean }>()
defineEmits<{ check: [] }>()
</script>

<template>
  <button class="icon-btn check" type="button" :disabled="checking" :aria-busy="checking" :aria-label="t('update.check')" @click="$emit('check')">
    <Icon name="refresh" :class="{ spin: checking }" />
    <span class="tip" aria-hidden="true">{{ t('update.check') }}</span>
  </button>
</template>

<style scoped>
.check { position: relative; }
.check:disabled { cursor: progress; }
.tip { position: absolute; right: 0; bottom: calc(100% + 8px); padding: 6px 10px; border-radius: 8px; background: var(--ink); color: var(--card); font-size: 14px; font-weight: 600; white-space: nowrap; visibility: hidden; opacity: 0; transform: translateY(4px); transition: opacity .15s, transform .15s, visibility .15s; z-index: 2; }
.tip::after { content: ''; position: absolute; left: 0; right: 0; top: 100%; height: 8px; }
.check:focus-visible .tip, .check[aria-busy='true'] .tip { visibility: visible; opacity: 1; transform: none; }
@media (hover: hover) { .check:hover .tip { visibility: visible; opacity: 1; transform: none; } }
@media (prefers-reduced-motion: reduce) { .tip { transition: none; } }
</style>
