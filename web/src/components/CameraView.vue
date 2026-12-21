<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { stamp } from '../history'
import { t } from '../i18n'
import { play } from '../mse'
import Icon from './Icon.vue'

const props = defineProps<{ entity: string; manual?: boolean }>()
const video = ref<HTMLVideoElement | null>(null)
const box = ref<HTMLElement | null>(null)
const playing = ref(false)
const started = ref(!props.manual)
const shotUrl = computed(() => `/api/v1/cameras/${encodeURIComponent(props.entity)}/snapshot`)
const shot = ref(0)
const POSTER_REFRESH = 60000
let stop: (() => void) | undefined
let refresh: ReturnType<typeof setInterval> | undefined
let asked = 0

async function reload() {
  if (!props.manual) return
  const mine = ++asked
  try {
    const res = await fetch(shotUrl.value, { method: 'HEAD', cache: 'no-store' })
    const at = Date.parse(res.headers.get('last-modified') ?? '')
    if (mine === asked) shot.value = res.ok && !Number.isNaN(at) ? at : 0
  } catch {
    if (mine === asked) shot.value = 0
  }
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
  if (video.value) stop = play(video.value, props.entity, (live) => (playing.value = live), props.manual ? halt : undefined)
}

function full() {
  void box.value?.requestFullscreen?.().catch(() => {})
}

onMounted(() => {
  start()
  void reload()
  refresh = setInterval(() => !started.value && reload(), POSTER_REFRESH)
})
watch(
  () => [props.entity, props.manual],
  () => {
    shot.value = 0
    start()
    void reload()
  },
)
onBeforeUnmount(() => {
  stop?.()
  clearInterval(refresh)
})
</script>

<template>
  <div ref="box" class="live">
    <img v-if="manual && !started && shot" class="poster" :src="`${shotUrl}?at=${shot}`" alt="" @error="shot = 0" />
    <span v-if="manual && !started && shot" class="tag">{{ stamp(shot) }}</span>
    <video ref="video" muted autoplay playsinline :aria-label="t('camera.live')"></video>
    <span v-if="playing" class="tag"><span class="dot"></span>{{ t('camera.liveTag') }}</span>
    <button v-else-if="!started" class="play" type="button" :aria-label="t('camera.play')" @click="connect"><Icon name="play" size="lg" /></button>
    <Icon v-else name="auto" size="xl" class="spin" />
    <button v-if="manual && started" class="icon-btn stop" type="button" :aria-label="t('camera.pause')" @click="halt"><Icon name="pause" /></button>
    <button class="icon-btn full" type="button" :aria-label="t('camera.fullScreen')" @click="full"><Icon name="expand" /></button>
  </div>
</template>
