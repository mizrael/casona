import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import type { Key } from './i18n'
import { allowMicrophone, microphonePermission, record } from './microphone'

export function useMicrophone(options: {
  online: () => boolean
  disabled: () => boolean
  begin: () => void
  cancel: () => void
  submit: (clip: Blob) => void
  fail: (error: Key) => void
}) {
  const permission = ref<PermissionState>('prompt')
  const requesting = ref(false)
  const holding = ref(false)
  const recording = ref(false)
  const seconds = ref(0)
  const levels = ref<number[]>([])
  const state = computed(() => {
    if (!options.online()) return 'offline'
    if (location.protocol !== 'https:' || !navigator.mediaDevices?.getUserMedia || !window.AudioWorkletNode) return 'unavailable'
    return permission.value
  })
  const available = computed(() => state.value === 'granted' || state.value === 'prompt')
  const notice = computed(() => {
    if (state.value === 'offline') return 'voice.offline'
    if (state.value === 'denied') return 'voice.blocked'
    if (state.value === 'unavailable') return 'voice.unavailable'
    return undefined
  })
  let finish: ReturnType<typeof record> | undefined

  onMounted(async () => {
    const value = await microphonePermission()
    if (!requesting.value && permission.value === 'prompt') permission.value = value
  })
  onBeforeUnmount(stop)

  async function allow() {
    if (requesting.value || options.disabled()) return
    requesting.value = true
    options.begin()
    const problem = await allowMicrophone()
    requesting.value = false
    if (!problem) permission.value = 'granted'
    else if (problem === 'voice.blocked') permission.value = 'denied'
    else options.fail(problem)
  }

  function stop() {
    finish?.(false)
  }

  function cancel() {
    stop()
    options.cancel()
  }

  function hold(event: PointerEvent | KeyboardEvent) {
    if (holding.value || requesting.value || options.disabled()) return
    if (event instanceof PointerEvent) {
      if (!event.isPrimary || event.button !== 0) return
    } else if (event.repeat || (event.key !== ' ' && event.key !== 'Enter')) return
    event.preventDefault()
    options.begin()
    if (state.value !== 'granted') return

    holding.value = true
    const controller = new AbortController()
    const listeners = { signal: controller.signal, capture: true }
    function interrupt() {
      if (recording.value) cancel()
      else finish?.(true)
    }
    window.addEventListener('blur', interrupt, { signal: controller.signal })
    window.addEventListener('pagehide', interrupt, listeners)
    document.addEventListener('visibilitychange', interrupt, listeners)
    window.addEventListener('keydown', (down) => {
      if (down.key === 'Escape') {
        down.preventDefault()
        cancel()
      } else if (event instanceof KeyboardEvent && down.key === event.key) down.preventDefault()
    }, listeners)
    if (event instanceof PointerEvent) {
      window.addEventListener('pointerup', (up) => {
        if (up.pointerId !== event.pointerId) return
        if (document.elementFromPoint(up.clientX, up.clientY)?.closest('[data-mic-cancel]')) cancel()
        else finish?.(true)
      }, listeners)
      window.addEventListener('pointercancel', (up) => {
        if (up.pointerId === event.pointerId) interrupt()
      }, listeners)
    } else {
      window.addEventListener('keyup', (up) => {
        if (up.key !== event.key) return
        up.preventDefault()
        finish?.(true)
      }, listeners)
    }
    finish = record(() => {
      seconds.value = 0
      levels.value = Array(13).fill(0)
      recording.value = true
    }, (elapsed, peak) => {
      seconds.value = elapsed
      levels.value.push(peak)
      levels.value.shift()
    }, (result) => {
      controller.abort()
      holding.value = false
      recording.value = false
      finish = undefined
      if (result instanceof Blob) options.submit(result)
      else if (result === 'voice.blocked') permission.value = 'denied'
      else if (result) options.fail(result)
    })
  }

  const press = { pointerdown: hold, keydown: hold, contextmenu: (event: Event) => event.preventDefault() }
  return reactive({ state, available, notice, requesting, holding, recording, seconds, levels, allow, press, stop })
}

export type Microphone = ReturnType<typeof useMicrophone>
