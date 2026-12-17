<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { t } from '../i18n'
import { play } from '../mse'
import Icon from './Icon.vue'

const props = defineProps<{ entity: string }>()
const video = ref<HTMLVideoElement | null>(null)
const box = ref<HTMLElement | null>(null)
const playing = ref(false)
let stop: (() => void) | undefined

function start() {
  stop?.()
  playing.value = false
  if (video.value) stop = play(video.value, props.entity, (live) => (playing.value = live))
}

function full() {
  void box.value?.requestFullscreen?.().catch(() => {})
}

onMounted(start)
watch(() => props.entity, start)
onBeforeUnmount(() => stop?.())
</script>

<template>
  <div ref="box" class="live">
    <video ref="video" muted autoplay playsinline :aria-label="t('camera.live')"></video>
    <span v-if="playing" class="tag"><span class="dot"></span>{{ t('camera.liveTag') }}</span>
    <Icon v-else name="auto" size="xl" class="spin" />
    <button class="icon-btn full" type="button" :aria-label="t('camera.fullScreen')" @click="full"><Icon name="expand" /></button>
  </div>
</template>
