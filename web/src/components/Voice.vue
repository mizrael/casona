<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { describeAction, useAssistant } from '../assistant'
import { inLanguage, t } from '../i18n'
import { allowMicrophone, microphonePermission, record } from '../microphone'
import Icon from './Icon.vue'

const { online, busy, reply, error, pending, remaining, refresh, submit, reset } = useAssistant()
const sheet = ref<HTMLDialogElement>()
const text = ref('')
const recording = ref(false)
const permission = ref<PermissionState>('prompt')
const requesting = ref(false)
const seconds = ref(0)
const levels = ref<number[]>([])
const mic = computed(() => {
  if (!online.value) return 'offline'
  if (location.protocol !== 'https:' || !navigator.mediaDevices?.getUserMedia || !window.AudioWorkletNode) return 'unavailable'
  return permission.value
})
const available = computed(() => mic.value === 'prompt' || mic.value === 'granted')
const notice = computed(() => {
  if (error.value) return error.value
  if (reply.value) return undefined
  if (mic.value === 'offline') return 'voice.offline'
  if (mic.value === 'denied') return 'voice.blocked'
  if (mic.value === 'unavailable') return 'voice.unavailable'
  return undefined
})
const lang = computed(() => reply.value?.language)
const actions = computed(() => reply.value?.actions.map((action) => describeAction(action, lang.value)))
const success = computed(() => reply.value?.outcome === 'ok' && !error.value)
let statusTimer: ReturnType<typeof setInterval>
let finish: ReturnType<typeof record> | undefined

onMounted(async () => {
  void refresh()
  statusTimer = setInterval(refresh, 30000)
  const state = await microphonePermission()
  if (!requesting.value && permission.value === 'prompt') permission.value = state
})

onBeforeUnmount(() => {
  clearInterval(statusTimer)
  close()
})

function close() {
  finish?.(false)
  reset()
  text.value = ''
  sheet.value?.close()
}

function open() {
  reset()
  if (!sheet.value?.open) sheet.value?.showModal()
}

async function allow() {
  if (requesting.value) return
  requesting.value = true
  reset()
  const problem = await allowMicrophone()
  requesting.value = false
  if (!problem) permission.value = 'granted'
  else if (problem === 'voice.blocked') permission.value = 'denied'
  else if (sheet.value?.open && !busy.value && !reply.value) error.value = problem
}

function hold(event: PointerEvent | KeyboardEvent) {
  if (finish || requesting.value || busy.value || pending.value) return
  if (event instanceof PointerEvent) {
    if (!event.isPrimary || event.button !== 0) return
  } else if (event.repeat || (event.key !== ' ' && event.key !== 'Enter')) return
  event.preventDefault()
  open()
  if (mic.value !== 'granted') return

  const controller = new AbortController()
  const options = { signal: controller.signal, capture: true }
  function interrupt() {
    if (recording.value) close()
    else finish?.(true)
  }
  window.addEventListener('blur', interrupt, { signal: controller.signal })
  window.addEventListener('pagehide', interrupt, options)
  document.addEventListener('visibilitychange', interrupt, options)
  if (event instanceof PointerEvent) {
    window.addEventListener('pointerup', (up) => {
      if (up.pointerId !== event.pointerId) return
      if (document.elementFromPoint(up.clientX, up.clientY)?.closest('.voice-close')) close()
      else finish?.(true)
    }, options)
    window.addEventListener('pointercancel', (cancel) => {
      if (cancel.pointerId === event.pointerId) interrupt()
    }, options)
  } else {
    window.addEventListener('keydown', (down) => {
      if (down.key === event.key) down.preventDefault()
    }, options)
    window.addEventListener('keyup', (up) => {
      if (up.key !== event.key) return
      up.preventDefault()
      finish?.(true)
    }, options)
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
    recording.value = false
    finish = undefined
    if (result instanceof Blob) void submit(result)
    else if (result === 'voice.blocked') permission.value = 'denied'
    else if (result) error.value = result
  })
}

function typeCommand() {
  finish?.(false)
  void submit(text.value)
}

const press = {
  pointerdown: hold,
  keydown: hold,
  contextmenu: (event: Event) => event.preventDefault(),
  click: (event: MouseEvent) => {
    if (!event.detail && !recording.value && !busy.value) open()
  },
}
</script>

<template>
  <button class="btn fab mic-fab" type="button" :aria-label="available ? t('voice.hold') : t('logs.command')" aria-haspopup="dialog" :disabled="!!busy" v-on="press">
    <Icon :name="available ? 'mic' : 'micoff'" size="lg" />
  </button>
  <dialog ref="sheet" class="sheet" :aria-label="t('voice.title')" @cancel.prevent="close">
    <button class="icon-btn voice-close" :class="{ target: recording }" type="button" :aria-label="t(recording || pending ? 'common.cancel' : 'common.close')" @click="close"><Icon name="x" /></button>
    <div aria-live="polite">
      <template v-if="recording">
        <div class="meter" aria-hidden="true"><span v-for="(level, i) in levels" :key="i" :style="{ height: `${6 + Math.min(34, level * 100)}px` }"></span></div>
        <div class="bigmic rec" role="img" :aria-label="t('voice.recording')"><Icon name="mic" size="xl" /></div>
        <div class="timer" role="timer">0:0{{ seconds }} / 0:10</div>
      </template>
      <template v-else-if="busy">
        <div class="bigmic busy" role="status" :aria-label="t(busy)"><Icon name="wave" size="xl" /></div>
        <div class="said">…</div>
      </template>
      <template v-else>
        <div v-if="reply || (!notice && mic === 'granted')" class="badges">
          <span v-if="!reply" class="pill ok"><Icon name="check" />{{ t('voice.ready') }}</span>
          <span v-if="lang" class="pill">{{ lang.toUpperCase() }}</span>
          <span v-if="pending" class="pill"><Icon name="shield" /></span>
        </div>
        <div v-if="reply?.text" class="said" :lang="lang ?? undefined">“{{ reply.text }}”</div>
        <div v-if="notice" class="errbox" role="alert" :lang="lang ?? undefined">
          <Icon :name="notice === 'voice.expired' ? 'clock' : !available ? 'micoff' : 'err'" />
          {{ inLanguage(notice, lang) }}
        </div>
        <div v-if="!reply && (!available || !notice)" :class="['bigmic', available ? 'ready' : 'off']"><Icon :name="available ? 'mic' : 'micoff'" size="xl" /></div>
        <section v-if="pending || success" :class="['card', success ? 'done' : 'confirm']" :lang="lang ?? undefined">
          <div v-for="(action, i) in actions" :key="i" class="row">
            <span class="ico"><Icon :name="action.icon" /></span>
            <span class="name">{{ action.name }}<small>{{ action.detail }}</small></span>
            <strong>{{ action.command }}</strong>
            <span v-if="success" class="ico check" role="img" :aria-label="inLanguage('common.done', lang)"><Icon name="check" /></span>
          </div>
        </section>
      </template>
    </div>
    <template v-if="pending">
      <div class="timer" role="timer">
        <div class="bar"><span :style="{ flex: remaining }"></span><span class="off" :style="{ flex: 30 - remaining }"></span></div>
        {{ remaining }} s
      </div>
      <div class="actions">
        <button type="button" class="btn secondary" @click="close"><Icon name="x" />{{ t('common.cancel') }}</button>
        <button type="button" class="btn" @click="submit()"><Icon name="check" />{{ t('voice.confirm') }}</button>
      </div>
    </template>
    <template v-else-if="!recording && !busy">
      <button v-if="mic === 'granted'" type="button" class="btn block again" :class="{ secondary: success }" v-on="press">
        <Icon name="mic" />{{ reply ? t('voice.again') : t('voice.hold') }}
      </button>
      <template v-else-if="mic === 'prompt' || mic === 'denied'">
        <p v-if="mic === 'denied'" class="hint">{{ t('voice.hint') }}</p>
        <button type="button" class="btn block" :class="{ secondary: mic === 'denied' }" :disabled="requesting" @click="allow">
          <Icon :name="mic === 'denied' ? 'auto' : 'mic'" :class="{ spin: requesting }" />{{ t(mic === 'denied' ? 'voice.recheck' : 'voice.allow') }}
        </button>
      </template>
      <form v-if="!reply || mic !== 'granted'" class="copy" @submit.prevent="typeCommand">
        <div class="field">
          <label class="sr" for="voice-text">{{ t('logs.command') }}</label>
          <input id="voice-text" v-model="text" autocomplete="off" maxlength="1024" :placeholder="t('logs.command')" required />
        </div>
        <button class="icon-btn" :disabled="!text.trim()" :aria-label="t('voice.send')"><Icon name="arrow" /></button>
      </form>
    </template>
  </dialog>
</template>

<style scoped>
.mic-fab, .again { touch-action: none; user-select: none; -webkit-touch-callout: none; }
.mic-fab { width: 72px; height: 72px; background: var(--ink); box-shadow: 0 8px 20px #0004; }
@media (max-width: 899px) {
  .mic-fab { left: 50%; transform: translateX(-50%); }
  .solo .mic-fab { bottom: 20px; }
}
.sheet { width: 100%; max-width: 560px; max-height: 95dvh; margin: auto auto 0; border: 0; border-radius: 28px 28px 0 0; color: var(--ink); padding: 20px 20px max(40px, env(safe-area-inset-bottom)); overflow-wrap: anywhere; }
.sheet::backdrop { background: #f6f2eca6; backdrop-filter: blur(2px); }
@media (min-width: 900px) {
  .sheet { margin: auto; border-radius: 28px; padding: 28px; }
}
.voice-close { position: absolute; top: 14px; right: 14px; background: var(--bg); }
.voice-close.target { background: #fbecea; color: #a3251a; box-shadow: 0 0 0 4px #f6d9d5; }
.errbox { margin-right: 56px; }
.hint { text-align: center; color: var(--muted); font-size: 14px; }
.badges, .meter { display: flex; gap: 4px; align-items: center; justify-content: center; min-height: 48px; }
.meter span { width: 6px; border-radius: 99px; background: #a3251a; }
.bigmic { width: 132px; height: 132px; border-radius: 50%; border: 0; display: grid; place-items: center; margin: 28px auto; color: white; }
.rec { background: #a3251a; box-shadow: 0 0 0 14px #f6d9d5, 0 0 0 28px #fbecea; }
.bigmic.off { background: #e3dbd0; color: var(--muted); }
.bigmic.ready { background: var(--accent); box-shadow: 0 0 0 12px var(--accent-soft); }
.busy, .copy button { background: var(--accent); color: white; }
@media (prefers-reduced-motion: no-preference) {
  .busy { animation: pulse 1.2s ease-in-out infinite; }
}
@keyframes pulse { 50% { box-shadow: 0 0 0 16px var(--accent-soft); } }
.said { font-size: 24px; font-weight: 800; text-align: center; margin: 8px 0 16px; }
.timer { padding-top: 12px; text-align: center; font-weight: 800; font-variant-numeric: tabular-nums; color: var(--muted); }
.bar { height: 6px; margin-bottom: 8px; }
.done { background: var(--ok-soft); }
.check { background: var(--ok); color: white; }
.confirm { border: 3px solid var(--accent); }
.row strong { max-width: 40%; text-align: right; }
.actions .btn { padding: 0 10px; }
.again, .copy { margin-top: 18px; }
.copy .field { flex: 1; min-width: 0; margin: 0; }
.copy button:disabled { opacity: .55; }
</style>
