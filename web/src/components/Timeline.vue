<script setup lang="ts">
import type { Segment } from '../history'
import { t } from '../i18n'

defineProps<{ segments: Segment[]; label: string }>()
</script>

<template>
  <div class="bar" role="img" :aria-label="label">
    <span v-for="(s, i) in segments" :key="i" :class="{ off: !s.on }" :style="{ flex: s.share }"></span>
  </div>
  <div class="axis" aria-hidden="true"><span>-24 h</span><span>-12 h</span><span>{{ t('common.now') }}</span></div>
</template>
