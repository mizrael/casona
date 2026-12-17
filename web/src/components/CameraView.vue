<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { t } from '../i18n'
import { play } from '../mse'
import Icon from './Icon.vue'

const props = defineProps<{ entity: string; manual?: boolean }>()
const video = ref<HTMLVideoElement | null>(null)
const box = ref<HTMLElement | null>(null)
const playing = ref(false)
const started = ref(!props.manual)
const poster = ref(true)
const version = ref(0)
const posterUrl = computed(() => `/api/v1/cameras/${encodeURIComponent(props.entity)}/snapshot?v=${version.value}`)
const POSTER_REFRESH = 60000
let stop: (() => void) | undefined
let refresh: ReturnType<typeof setInterval> | undefined

function reload() {
  poster.value = true
  version.value++
}

function start() {
  stop?.()
  stop = undefined
  playing.value = false
  started.value = !props.manual
  if (started.value) connect()
}

function halt() {
  stop?.()
  stop = undefined
  playing.value = false
  started.value = false
  reload()
}

function connect() {
  started.value = true
  if (video.value) stop = play(video.value, props.entity, (live) => (playing.value = live))
}

function full() {
  void box.value?.requestFullscreen?.().catch(() => {})
}

onMounted(() => {
  start()
  refresh = setInterval(() => !started.value && reload(), POSTER_REFRESH)
})
watch(() => [props.entity, props.manual], start)
onBeforeUnmount(() => {
  stop?.()
  clearInterval(refresh)
})
</script>

<template>
  <div ref="box" class="live">
    <img v-if="manual && !started && poster" class="poster" :src="posterUrl" alt="" @error="poster = false" />
    <video ref="video" muted autoplay playsinline :aria-label="t('camera.live')"></video>
    <span v-if="playing" class="tag"><span class="dot"></span>{{ t('camera.liveTag') }}</span>
    <button v-else-if="!started" class="play" type="button" :aria-label="t('camera.play')" @click="connect"><Icon name="play" size="xl" /></button>
    <Icon v-else name="auto" size="xl" class="spin" />
    <button v-if="manual && started" class="icon-btn stop" type="button" :aria-label="t('camera.pause')" @click="halt"><Icon name="pause" /></button>
    <button class="icon-btn full" type="button" :aria-label="t('camera.fullScreen')" @click="full"><Icon name="expand" /></button>
  </div>
</template>
